#![allow(clippy::expect_used)]
//! The list against a store that fails at every point. The store keeps what a database would
//! have after a crash at that moment, so looking into it is the restart.
use super::list::MOST_STORED_CORPSES;
use super::*;
use crate::domain::bestiary::BestiaryRace;
use crate::domain::progression::{
    FiniteProgressionPolicy, LevelThreshold, ProgressionRevisionContext,
};
use crate::durability::bestiary_progress::{BestiaryCredit, BestiaryKillOccurrence};
use crate::durability::channel_batch::{
    ChannelBatch, ChannelBatchId, ChannelSave, ChannelStore, GROUP_TIME, KillMember, LastSaves,
    OpenFailure, SAVE_STREAMS, SaveOutcome, SaveRefusal, SaveRefusalReason, SavedBatch,
};
use crate::durability::character_build::{BuildFormula, BuildOccurrence, DurableBuildState};
use crate::durability::character_condition_snapshot::CharacterConditionSnapshot;
use crate::durability::character_last_position::{LastPositionCell, LastPositionRecord};
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::hunting_xp::HuntingXpModifiers;
use crate::durability::item_mint::{GroundItemInstance, GroundPlacement, TypedDefinitionRef};
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_queue::{
    QueuedFuture, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::durability::item_transfer::{BackpackEntry, InventoryItem};
use crate::durability::spell_owner_commit::SpellLane;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::foundation::{ChannelId, GameSessionId, WorldId};
use crate::gameplay_transport::list_end::{holds, lets_in};
use oteryn_foundation::CancellationToken;
use oteryn_simulation_determinism::{ExactI64, RoundingMode};
use std::collections::{BTreeMap, VecDeque};

const A: u8 = 1;
const B: u8 = 2;
const C: u8 = 3;

const fn id(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn session(seed: u8) -> SaveSession {
    SaveSession {
        character: CharacterId::from_bytes(id(seed)).expect("character"),
        game_session: GameSessionId::decode(&id(seed + 100)).expect("session"),
        lease_generation: 1,
    }
}

fn scope() -> RuntimeScopeRefV1 {
    RuntimeScopeRefV1::channel(
        WorldId::decode(&id(42)).expect("world"),
        ChannelId::decode(&id(43)).expect("channel"),
    )
}

fn generation() -> ScopeOwnershipGeneration {
    ScopeOwnershipGeneration::new(1).expect("generation")
}

/// Level 2 begins at 1000.
pub(in crate::gameplay_transport) fn rules() -> Option<Arc<dyn ExperienceRules>> {
    let revision = |name: &str| format!("{name}-1");
    let level = |level, minimum| LevelThreshold {
        level,
        minimum_experience: ExactI64::new(minimum),
    };
    Some(Arc::new(FiniteProgressionPolicy {
        context: ProgressionRevisionContext {
            profile: revision("profile"),
            ruleset: revision("ruleset"),
            content: revision("content"),
            simulation: revision("simulation"),
            evidence: revision("evidence"),
            declaration: revision("declaration"),
        },
        policy_revision: revision("policy"),
        reward_revision: revision("reward"),
        death_policy_revision: revision("death"),
        declared_difference_revision: revision("declaration"),
        thresholds: [level(1, 0), level(2, 1_000)],
        terminal_exclusive_experience: ExactI64::new(1_000_000),
        death_loss_numerator: 1,
        death_loss_denominator: 1,
        death_loss_rounding: RoundingMode::Floor,
    }))
}

fn journal() -> ChannelJournal {
    ChannelJournal::new(true, scope(), generation(), rules(), Timing::default())
}

/// The Characters in memory, and the kills that reward them.
struct Memory {
    points: BTreeMap<u8, ExperiencePoint>,
    kills: u8,
}

impl Memory {
    fn new() -> Self {
        let start = ExperiencePoint { level: 1, total: 0 };
        Self {
            points: [A, B, C].map(|seed| (seed, start)).into(),
            kills: 0,
        }
    }

    /// A kill that gives each of `members` the same `amount`.
    fn kill(
        &mut self,
        journal: &ChannelJournal,
        members: &[u8],
        amount: i64,
    ) -> Result<(), NotRecorded> {
        self.kills += 1;
        let facts = kill(self.kills, members, amount);
        let starts: Vec<_> = members
            .iter()
            .map(|seed| (session(*seed).character, self.points[seed]))
            .collect();
        let steps = journal.record_kill(facts, &starts, None)?;
        for (seed, step) in members.iter().zip(steps) {
            self.points.insert(*seed, step.after);
        }
        Ok(())
    }

    fn total(&self, seed: u8) -> i64 {
        self.points[&seed].total
    }
}

fn kill(sequence: u8, members: &[u8], amount: i64) -> KillFacts {
    let mut death_key = Vec::with_capacity(52);
    death_key.extend_from_slice(&id(42));
    death_key.extend_from_slice(&id(43));
    death_key.extend_from_slice(&1_u64.to_be_bytes());
    death_key.extend_from_slice(&7_u32.to_be_bytes());
    death_key.extend_from_slice(&u64::from(sequence).to_be_bytes());
    let shared = members.len() > 1;
    let party = shared.then_some((id(200), 1));
    KillFacts {
        death_key,
        principal: session(members[0]).character,
        creature: "rat".into(),
        base_xp: amount,
        death_at_us: 1_700_000_000_000_000,
        shared,
        party,
        members: members
            .iter()
            .map(|seed| {
                let mut occurrence = id(sequence);
                occurrence[0] = *seed;
                KillMember {
                    session: session(*seed),
                    raw_share: amount,
                    shared,
                    party,
                    modifiers: HuntingXpModifiers {
                        prey_slot: None,
                        prey_epoch: None,
                        prey_grade: None,
                        prey_percent: 100,
                        xp_boost_percent: 0,
                        stamina_minutes: 2_520,
                        level: 1,
                    },
                    reward: Some((
                        ExperienceRewardOccurrence::from_bytes(occurrence).expect("reward"),
                        amount,
                    )),
                }
            })
            .collect(),
        bestiary: None,
    }
}

fn position(sequence: u64, x: i32) -> PositionValue {
    PositionValue {
        write_sequence: sequence,
        record: LastPositionRecord {
            world_id: scope().world_id(),
            cell: LastPositionCell { x, y: 6, floor: 7 },
            coordinate_frame_digest: [1; 32],
            map_revision_digest: [2; 32],
            server_artifact_digest: [3; 32],
            vitals: None,
            rest: None,
        },
    }
}

fn conditions() -> ConditionValue {
    ConditionValue {
        taken_at: std::time::Instant::now(),
        snapshot: CharacterConditionSnapshot {
            lease_generation: 1,
            content_digest: [4; 32],
            conditions: serde_json::json!({"schema": 1, "conditions": []}),
            pve_logout_deadline: None,
            spell_cooldowns: Vec::new(),
        },
    }
}

/// An action whose statements are never run here: the store below only orders and counts.
#[derive(Debug)]
struct NoStatements;

impl QueuedItemWrite for NoStatements {
    fn write<'t>(
        &'t self,
        _: &'t mut Type2Transaction<'_>,
        _: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(std::future::ready(Err(QueuedItemError::Refused)))
    }
}

/// Action `number` of `actor` on these items.
fn item(number: u8, actor: u8, touches: &[u8]) -> QueuedItem {
    QueuedItem {
        id: id(number),
        session: session(actor),
        scope: scope(),
        generation: generation(),
        touches: touches.iter().map(|seed| id(*seed)).collect(),
        keys: touches.iter().map(|seed| id(*seed)).collect(),
        lane: None,
        ground: None,
        lifted: None,
        corpse: None,
        beside: false,
        values: false,
        write: Arc::new(NoStatements),
    }
}

/// Carried items that differ by `sign`.
fn inventory(sign: u16) -> ItemUseInventory {
    ItemUseInventory {
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        equipment: Vec::new(),
        backpack: None,
        nested: Vec::new(),
        keys: vec![([9; 16], sign)],
        fluids: BTreeMap::new(),
        bound: Default::default(),
        timed: Default::default(),
        torches: Default::default(),
    }
}

/// Read the carried items of `actor`, as after a login.
fn load(journal: &ChannelJournal, actor: u8) {
    let read = journal
        .begin_carried_read(session(actor))
        .expect("nothing is unsaved");
    assert!(journal.keep_carried(read, Arc::new(inventory(0))));
}

/// Do action `number` from what memory shows now.
fn act(journal: &ChannelJournal, number: u8, actor: u8, touches: &[u8]) -> Result<(), NotRecorded> {
    let from = journal
        .carried(session(actor))
        .expect("the carried items are known");
    journal.record_item(
        item(number, actor, touches),
        &from,
        inventory(u16::from(number)),
    )
}

/// What happens to one send of a save.
#[derive(Debug, Clone, Copy)]
enum Fault {
    /// The database is not reached.
    NotSent,
    /// The connection breaks before the COMMIT arrives.
    LostBefore,
    /// The connection breaks after the COMMIT.
    LostAfter,
    /// Another owner writes now.
    LostRight,
    /// The item is not as the action expects, although nothing was wrong with the action.
    Refused,
}

/// What is durable.
#[derive(Default)]
struct Durable {
    /// How many saves with a number were committed.
    number: u64,
    /// The last number and identity in each stream.
    last: BTreeMap<u8, u64>,
    ids: BTreeMap<u8, ChannelBatchId>,
    /// How many saves the store takes at once. 0 is one.
    streams: usize,
    /// How many more times the store cannot be opened.
    closed: usize,
    /// The saves on their way: the stream, and the Characters and items that each one has.
    out: Vec<(u8, Vec<[u8; 16]>)>,
    /// The most saves that were on their way at once.
    most_out: usize,
    totals: BTreeMap<CharacterId, i64>,
    positions: BTreeMap<CharacterId, i32>,
    /// The Characters with stored conditions.
    conditions: Vec<CharacterId>,
    deaths: Vec<Vec<u8>>,
    /// The committed item actions, in the order of their transactions.
    items: Vec<[u8; 16]>,
    /// The guards refuse this item action.
    bad_item: Option<[u8; 16]>,
    faults: VecDeque<Fault>,
    /// No answer before this moment.
    down_until: Option<Instant>,
    /// Every COMMIT takes this long.
    latency: Duration,
    /// Every item action takes this long, under the lock that [`GROUP_TIME`] bounds.
    item_takes: Duration,
    /// A constraint refuses the kill with this sequence, without a name.
    bad_kill: Option<u8>,
    /// The sessions of this Character are over in the database.
    ended: Option<u8>,
    sends: usize,
    /// How many item actions each send had.
    groups: Vec<usize>,
    /// A newer owner has the scope since before the first save.
    replaced: bool,
}

#[derive(Default)]
struct Store(Mutex<Durable>);

impl Store {
    fn with<T>(&self, work: impl FnOnce(&mut Durable) -> T) -> T {
        work(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn total(&self, seed: u8) -> i64 {
        self.with(|durable| {
            durable
                .totals
                .get(&session(seed).character)
                .copied()
                .unwrap_or(0)
        })
    }
}

impl Durable {
    /// No two saves on their way may share an owner, or the later one could be committed first.
    fn begin(&mut self, save: &ChannelSave) {
        let batch = save.batch.iter().flat_map(|batch| &batch.characters);
        let actors = save.items.iter().map(|item| item.session.character);
        let owners: Vec<_> = batch
            .map(|save| save.session.character)
            .chain(actors)
            .map(|character| *character.as_bytes())
            .chain(save.items.iter().flat_map(|item| item.touches.clone()))
            .collect();
        for (stream, others) in &self.out {
            assert_ne!(*stream, save.stream, "one save of a stream at a time");
            assert!(owners.iter().all(|owner| !others.contains(owner)));
        }
        self.out.push((save.stream, owners));
        self.most_out = self.most_out.max(self.out.len());
        assert!(self.most_out <= self.streams.max(1));
    }

    /// The batch is written last, so the refusal of an item action comes before its own.
    fn refusal(&self, save: &ChannelSave) -> Option<SaveRefusal> {
        save.items
            .iter()
            .find(|item| self.bad_item == Some(item.id))
            .map(|item| item_changed(item.id))
            .or_else(|| save.batch.as_ref().and_then(|batch| self.bad_batch(batch)))
    }

    fn bad_batch(&self, batch: &ChannelBatch) -> Option<SaveRefusal> {
        let named = self.ended.map(|seed| session(seed).character);
        if let Some(character) = named
            && batch
                .characters
                .iter()
                .any(|save| save.session.character == character)
        {
            return Some(SaveRefusal {
                characters: vec![character],
                item: None,
                reason: SaveRefusalReason::SessionEnded,
            });
        }
        batch
            .kills
            .iter()
            .any(|kill| kill.death_key.last() == self.bad_kill.as_ref())
            .then_some(SaveRefusal {
                characters: Vec::new(),
                item: None,
                reason: SaveRefusalReason::Database,
            })
    }

    /// How many item actions of this save an earlier send committed: the number tells it, and
    /// without a batch each receipt does.
    fn has(&self, save: &ChannelSave) -> Option<usize> {
        let known = |item: &Arc<QueuedItem>| self.items.contains(&item.id);
        let count = save.items.iter().take_while(|item| known(item)).count();
        assert!(
            !save.items.iter().skip(count).any(known),
            "what is committed of a group is a prefix of it"
        );
        match &save.batch {
            Some(batch) => {
                let id = self.ids.get(&save.stream);
                let items = id.and_then(|id| batch.id.items_of(*id));
                assert!(items.is_none_or(|items| items == count));
                items
            }
            None => (count == save.items.len()).then_some(count),
        }
    }

    /// How many item actions of `save` are written before its time is over.
    fn written(&self, save: &ChannelSave) -> usize {
        let mut held = Duration::ZERO;
        let in_time = save.items.iter().take_while(|_| {
            let starts = held < GROUP_TIME;
            held += self.item_takes;
            starts
        });
        in_time.count()
    }

    /// The whole save or nothing, as one transaction. An action with a receipt changes nothing.
    fn apply(&mut self, save: &ChannelSave) {
        if let Some(batch) = &save.batch {
            self.apply_batch(save.stream, batch);
        }
        for item in &save.items {
            if !self.items.contains(&item.id) {
                self.items.push(item.id);
            }
        }
    }

    fn apply_batch(&mut self, stream: u8, batch: &ChannelBatch) {
        let last = self.last.entry(stream).or_default();
        assert_eq!(batch.number, *last + 1, "one save after the other");
        *last = batch.number;
        for save in &batch.characters {
            let character = save.session.character;
            if let Some(group) = &save.experience {
                let total = self.totals.entry(character).or_insert(0);
                assert_eq!(
                    *total, group.before.total,
                    "the play starts from what is stored"
                );
                *total = group.after.total;
            }
            if let Some(position) = &save.position {
                self.positions.insert(character, position.record.cell.x);
            }
            if save.conditions.is_some() {
                self.conditions.push(character);
            }
        }
        for kill in &batch.kills {
            assert!(
                !self.deaths.contains(&kill.death_key),
                "a kill is paid once"
            );
            self.deaths.push(kill.death_key.clone());
        }
        self.number += 1;
        self.ids.insert(stream, batch.id);
    }
}

fn item_changed(item: [u8; 16]) -> SaveRefusal {
    SaveRefusal {
        characters: Vec::new(),
        item: Some(item),
        reason: SaveRefusalReason::ItemChanged,
    }
}

impl ChannelStore for Store {
    fn streams(&self) -> usize {
        self.with(|durable| durable.streams.max(1))
    }

    async fn open(
        &self,
        _: RuntimeScopeRefV1,
        _: ScopeOwnershipGeneration,
        _: Instant,
    ) -> Result<LastSaves, OpenFailure> {
        self.with(|durable| {
            // The saves of an owner that is gone are gone too.
            durable.out.clear();
            if durable.replaced {
                return Err(OpenFailure::LostRight);
            }
            if durable.closed > 0 {
                durable.closed -= 1;
                return Err(OpenFailure::Later);
            }
            let mut last = [0; SAVE_STREAMS];
            for (stream, number) in &durable.last {
                last[usize::from(*stream)] = *number;
            }
            Ok(last)
        })
    }

    async fn save(&self, save: &ChannelSave, _: Instant) -> SaveOutcome {
        assert!(save.valid(), "the owner sends only well formed saves");
        let (latency, written) = self.with(|durable| {
            durable.begin(save);
            durable.sends += 1;
            durable.groups.push(save.items.len());
            let written = durable.written(save);
            let held = durable.item_takes * u32::try_from(written).expect("few");
            (durable.latency + held, written)
        });
        tokio::time::sleep(latency).await;
        self.with(|durable| {
            durable.out.retain(|(stream, _)| *stream != save.stream);
            if durable
                .down_until
                .is_some_and(|until| Instant::now() < until)
            {
                return SaveOutcome::Retry;
            }
            let fault = durable.faults.pop_front();
            match fault {
                Some(Fault::NotSent) => return SaveOutcome::Retry,
                Some(Fault::LostBefore) => return SaveOutcome::Unknown,
                Some(Fault::LostRight) => return SaveOutcome::LostRight,
                Some(Fault::Refused) => {
                    let item = save.items.first().expect("an item action");
                    return SaveOutcome::Refused(item_changed(item.id));
                }
                Some(Fault::LostAfter) | None => {}
            }
            let saved = |items| SavedBatch {
                items,
                ..SavedBatch::default()
            };
            if let Some(items) = durable.has(save) {
                return SaveOutcome::AlreadySaved(saved(items));
            }
            let save = save.up_to(written).expect("every member is complete");
            if let Some(refusal) = durable.refusal(&save) {
                return SaveOutcome::Refused(refusal);
            }
            durable.apply(&save);
            match fault {
                Some(_) => SaveOutcome::Unknown,
                None => SaveOutcome::Saved(saved(written)),
            }
        })
    }
}

#[derive(Default)]
struct Owner(Mutex<Vec<SaveReport>>);

impl Owner {
    fn with<T>(&self, look: impl FnOnce(&[SaveReport]) -> T) -> T {
        look(&self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn dropped(&self) -> Vec<(Vec<CharacterId>, usize)> {
        self.with(|reports| {
            reports
                .iter()
                .filter_map(|report| match report {
                    SaveReport::Dropped {
                        characters,
                        entries,
                        ..
                    } => Some((characters.clone(), *entries)),
                    _ => None,
                })
                .collect()
        })
    }
}

impl ChannelOwner for Owner {
    async fn collect(&self, _: &ChannelJournal) {}

    fn report(&self, report: SaveReport) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(report);
    }
}

/// An owner that knows one position and tells it when it is asked.
struct Walker;

impl ChannelOwner for Walker {
    async fn collect(&self, journal: &ChannelJournal) {
        journal
            .record_position(session(A), position(1, 100))
            .expect("the list is open");
    }

    fn report(&self, _: SaveReport) {}
}

/// The database does not answer at first while the node stops already. The last position of the
/// player is still asked for before the stop closes the list.
#[tokio::test(start_paused = true)]
async fn a_stop_before_the_store_opens_saves_the_last_values() {
    let (journal, store) = (journal(), Store::default());
    store.with(|durable| durable.closed = 2);
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    shutdown.cancel();
    let end = journal.run(&store, &Walker, &sequencer, &shutdown).await;
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(store.with(|durable| durable.number), 1);
}

/// Run `play` beside the saver. The saver is gone when it returns, as in a crash.
async fn beside<T>(
    journal: &ChannelJournal,
    store: &Store,
    owner: &Owner,
    play: impl Future<Output = T>,
) -> T {
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    tokio::select! {
        biased;
        result = play => result,
        end = journal.run(store, owner, &sequencer, &shutdown) => {
            unreachable!("the saver ended with {end:?}")
        }
    }
}

async fn seconds(count: u64) {
    tokio::time::sleep(Duration::from_secs(count)).await;
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(2)
}

/// Turned off: every change is refused with the order to write at once, an action that commits by
/// itself waits for nothing, and there is no saver.
#[tokio::test(start_paused = true)]
async fn while_it_is_off_everything_is_written_at_once() {
    let journal = ChannelJournal::new(false, scope(), generation(), rules(), Timing::default());
    assert_eq!(
        Memory::new().kill(&journal, &[A], 10),
        Err(NotRecorded::Off)
    );
    assert_eq!(
        journal.record_position(session(A), position(1, 100)),
        Err(NotRecorded::Off)
    );
    assert!(journal.commit_first(&[session(A)], soon()).await.is_ok());
    assert_eq!(journal.play(), Play::Normal);
    assert!(journal.accepts_sessions());
    let end = journal
        .run(
            &Store::default(),
            &Owner::default(),
            &CharacterRevisionSequencer::new(),
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(end, RunEnd::Off);
}

/// Many kills become one receipt with the value of the last one, and of a position only the
/// newest is written.
#[tokio::test(start_paused = true)]
async fn a_save_holds_the_final_values_in_the_order_of_play() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    beside(&journal, &store, &owner, async {
        memory.kill(&journal, &[A, B], 10).expect("kill");
        journal
            .record_position(session(A), position(1, 100))
            .expect("position");
        memory.kill(&journal, &[A], 5).expect("kill");
        journal
            .record_position(session(A), position(2, 101))
            .expect("position");
        journal
            .record_conditions(session(B), conditions())
            .expect("conditions");
        assert_eq!(store.total(A), 0, "nobody waited for the database");
        seconds(6).await;
    })
    .await;
    assert_eq!((store.total(A), store.total(B)), (15, 10));
    store.with(|durable| {
        assert_eq!(durable.number, 1);
        assert_eq!(durable.positions[&session(A).character], 101);
        assert_eq!(durable.conditions, [session(B).character]);
        assert_eq!(durable.deaths.len(), 2);
    });
}

/// DUR-02 6.1: whatever is durable is a prefix across Characters. A and B are paid by the same
/// kills, so their totals are equal in every state a crash can leave. The saver is stopped after
/// each of many moments and each kind of failure at each send.
#[tokio::test(start_paused = true)]
async fn a_crash_between_two_saves_leaves_a_prefix_across_characters() {
    let faults = [Fault::NotSent, Fault::LostBefore, Fault::LostAfter];
    for fault in faults {
        for at_send in 0..3 {
            for crash_after_ms in (500..16_000).step_by(700) {
                let (journal, store, owner) = (journal(), Store::default(), Owner::default());
                store.with(|durable| {
                    durable.latency = Duration::from_millis(200);
                    durable.faults = vec![fault; at_send].into();
                });
                let mut memory = Memory::new();
                let play = async {
                    // Longer than the last crash.
                    for _ in 0..100 {
                        let _ = memory.kill(&journal, &[A, B], 10);
                        let _ = memory.kill(&journal, &[C], 1);
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                };
                let crash = Duration::from_millis(crash_after_ms);
                let crashed = tokio::time::timeout(crash, beside(&journal, &store, &owner, play));
                assert!(crashed.await.is_err());
                let (a, b, c) = (store.total(A), store.total(B), store.total(C));
                assert_eq!(
                    a, b,
                    "{fault:?} at {at_send}, crash after {crash_after_ms} ms"
                );
                assert!(
                    (0..=1).contains(&(a / 10 - c)),
                    "no kill is left out: {a} {c}"
                );
            }
        }
    }
}

/// The save with a missing answer is sent again as it was. It is applied once in both cases, and
/// nothing newer goes out before.
#[tokio::test(start_paused = true)]
async fn an_unknown_commit_is_settled_by_its_number() {
    for fault in [Fault::LostBefore, Fault::LostAfter] {
        let (journal, store, owner) = (journal(), Store::default(), Owner::default());
        store.with(|durable| durable.faults = [fault].into());
        let mut memory = Memory::new();
        beside(&journal, &store, &owner, async {
            memory.kill(&journal, &[A], 10).expect("kill");
            tokio::time::sleep(Duration::from_millis(5_050)).await;
            memory.kill(&journal, &[A], 5).expect("kill");
            seconds(6).await;
        })
        .await;
        assert_eq!(store.total(A), 15, "{fault:?}");
        assert_eq!(store.with(|durable| durable.number), 2, "{fault:?}");
    }
}

/// What shows a Bestiary kill reads the store, so it is told once, and not before the save.
#[tokio::test(start_paused = true)]
async fn a_bestiary_kill_is_told_once_when_it_is_saved() {
    for fault in [Fault::LostBefore, Fault::LostAfter] {
        let (journal, store, owner) = (journal(), Store::default(), Owner::default());
        store.with(|durable| durable.faults = [fault].into());
        let start = ExperiencePoint { level: 1, total: 0 };
        let race =
            BestiaryRace::new("oteryn:creature.rat", "definition-1", vec![1, 2, 3]).expect("race");
        let mut facts = kill(1, &[A], 10);
        facts.bestiary = Some(BestiaryCredit::of(
            BestiaryKillOccurrence::from_bytes(id(1)).expect("occurrence"),
            &race,
            &BountyTalismanSnapshot::default(),
        ));
        beside(&journal, &store, &owner, async {
            journal
                .record_kill(facts, &[(session(A).character, start)], None)
                .expect("kill");
            assert_eq!(journal.take_saved_credits(), SavedCredits::default());
            seconds(12).await;
        })
        .await;
        assert_eq!(store.total(A), 10, "{fault:?}");
        let told = journal.take_saved_credits();
        let kill = (session(A).character, race.key().to_owned());
        assert_eq!(told.kills, [kill].into(), "{fault:?}");
        assert_eq!(journal.take_saved_credits(), SavedCredits::default());
    }
}

/// DUR-02 6.1: a trade waits until the loot and experience of both sides is saved, and
/// nothing of either side changes until the trade has its result.
#[tokio::test(start_paused = true)]
async fn a_trade_saves_the_pending_play_of_both_sides_first() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    beside(&journal, &store, &owner, async {
        memory.kill(&journal, &[A, C], 10).expect("kill");
        memory.kill(&journal, &[B], 20).expect("kill");
        let started = Instant::now();
        let parties = [session(A), session(B)];
        let trade = journal.commit_first(&parties, soon()).await.expect("ready");
        assert!(started.elapsed() < Duration::from_secs(1), "an early save");
        // C was saved with A: the save is a prefix, not a choice of Characters.
        assert_eq!(
            [A, B, C].map(|seed| store.total(seed)),
            [10, 20, 10],
            "both sides and all they had from others"
        );
        assert_eq!(memory.kill(&journal, &[B], 1), Err(NotRecorded::Frozen));
        assert_eq!(
            journal
                .commit_first(&[session(C), session(B)], soon())
                .await
                .err(),
            Some(NotReady::Busy),
            "never waited for, so never a deadlock"
        );
        // The refused freeze took nobody: C plays on.
        memory.kill(&journal, &[C], 1).expect("kill");
        drop(trade);
        journal.thawed(&parties).await;
        memory.kill(&journal, &[B], 1).expect("kill");
    })
    .await;
}

/// An action never commits on play that is not saved: no save in time means no trade.
#[tokio::test(start_paused = true)]
async fn a_trade_does_not_start_while_the_play_before_it_is_unsaved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.down_until = Some(Instant::now() + Duration::from_secs(5)));
    let mut memory = Memory::new();
    beside(&journal, &store, &owner, async {
        memory.kill(&journal, &[A], 10).expect("kill");
        let refused = journal.commit_first(&[session(A)], soon()).await.err();
        assert_eq!(refused, Some(NotReady::TryAgain));
        memory
            .kill(&journal, &[A], 10)
            .expect("not frozen any more");
        seconds(4).await;
        assert!(journal.commit_first(&[session(A)], soon()).await.is_ok());
        assert_eq!(store.total(A), 20);
    })
    .await;
}

/// Rule 3.1 and 3.2: brake at 7 s, hold at 10 s, disconnect after 60 s of it, and 3 s of
/// countdown when the database is back.
#[tokio::test(start_paused = true)]
async fn an_outage_brakes_at_seven_seconds_and_holds_at_ten() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.down_until = Some(Instant::now() + Duration::from_secs(75)));
    let mut memory = Memory::new();
    beside(&journal, &store, &owner, async {
        memory.kill(&journal, &[A], 10).expect("kill");
        tokio::time::sleep(Duration::from_millis(6_900)).await;
        assert_eq!(journal.play(), Play::Normal);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(journal.play(), Play::Brake);
        assert!(!journal.accepts_sessions());
        memory.kill(&journal, &[A], 10).expect("fighting goes on");
        seconds(3).await;
        assert_eq!(journal.play(), Play::Held);
        let total = memory.total(A);
        assert_eq!(memory.kill(&journal, &[A], 10), Err(NotRecorded::Held));
        assert_eq!(memory.total(A), total, "nothing happens in a hold");
        let trade = journal.commit_first(&[session(A)], soon()).await.err();
        assert_eq!(trade, Some(NotReady::TryAgain));
        seconds(61).await;
        assert_eq!(journal.play(), Play::HeldTooLong);
        assert_eq!(journal.ending(session(A)), Some(Ended::HeldTooLong));
        seconds(5).await;
        assert_eq!(journal.play(), Play::Held, "the countdown");
        seconds(3).await;
        assert_eq!(journal.play(), Play::Normal);
        assert_eq!(store.total(A), total, "all of it was saved");
        memory.kill(&journal, &[A], 10).expect("kill");
    })
    .await;
}

/// A step right after a look is collected five seconds later. Its age counts from the look.
#[tokio::test(start_paused = true)]
async fn a_movement_is_as_old_as_the_look_before_it() {
    let journal = journal();
    let look = Instant::now();
    seconds(5).await;
    journal
        .record_position_since(session(A), position(1, 100), look, Instant::now())
        .expect("step");
    assert_eq!(journal.play(), Play::Normal);
    seconds(5).await;
    assert_eq!(journal.play(), Play::Held);
}

/// What another writer has to save holds play like an entry, until it is saved.
#[tokio::test(start_paused = true)]
async fn what_the_list_cannot_carry_holds_play_too() {
    let journal = journal();
    journal.unsaved_beside(Some(Instant::now()));
    seconds(10).await;
    assert_eq!(journal.play(), Play::Held);
    journal.unsaved_beside(None);
    assert_eq!(journal.play(), Play::Held, "the countdown");
    seconds(4).await;
    assert_eq!(journal.play(), Play::Normal);
}

/// What ran before a hold goes on where it stood: the length of the hold is told once, and no body
/// is older for it, neither in memory nor in the store.
#[tokio::test(start_paused = true)]
async fn a_hold_ages_nothing() {
    let journal = journal();
    load(&journal, A);
    journal.unsaved_beside(Some(Instant::now()));
    seconds(5).await;
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    seconds(5).await;
    assert_eq!(journal.play(), Play::Held);
    seconds(27).await;
    assert_eq!(journal.age_held_corpses(), AgedCorpses::default());
    // Made two seconds before the hold, with four to lie.
    assert!(!journal.stored_corpse_is_over((71_000, 75_000), 100_000));
    journal.unsaved_beside(None);
    assert_eq!(journal.play(), Play::Held, "the countdown");
    seconds(3).await;
    assert_eq!(journal.play(), Play::Normal);
    assert!(journal.hold_to_end());
    assert_eq!(journal.end_hold(), Duration::from_secs(30));
    assert!(!journal.hold_to_end());
    assert_eq!(journal.end_hold(), Duration::ZERO, "once");
    assert!(!journal.stored_corpse_is_over((71_000, 75_000), 103_000));
    seconds(1).await;
    assert_eq!(journal.age_held_corpses(), AgedCorpses::default());
    assert!(!journal.corpse_is_free(id(CORPSE)));
    seconds(1).await;
    assert!(journal.stored_corpse_is_over((71_000, 75_000), 105_000));
    seconds(3).await;
    assert_eq!(journal.age_held_corpses().changed.len(), 1);
    assert!(journal.corpse_is_free(id(CORPSE)));
}

/// A place that no look can take is told once in a hold, and again in the next one.
#[tokio::test(start_paused = true)]
async fn a_place_that_holds_play_is_told_once() {
    let journal = journal();
    let since = Instant::now();
    journal.unsaved_beside(Some(since));
    seconds(5).await;
    assert!(!journal.tells_left_out(since));
    seconds(5).await;
    assert_eq!(journal.play(), Play::Held);
    assert!(journal.tells_left_out(since));
    assert!(!journal.tells_left_out(since));
    journal.unsaved_beside(None);
    assert_eq!(journal.play(), Play::Held, "the countdown");
    assert!(journal.tells_left_out(since));
}

/// The database never lets the owner in. The steps that players make meanwhile are collected, so
/// that their age holds play.
#[tokio::test(start_paused = true)]
async fn steps_before_the_store_opens_hold_play() {
    let (journal, store) = (journal(), Store::default());
    store.with(|durable| durable.closed = usize::MAX);
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    tokio::select! {
        biased;
        () = seconds(16) => {}
        end = journal.run(&store, &Stroller, &sequencer, &shutdown) => {
            unreachable!("the saver ended with {end:?}")
        }
    }
    assert_eq!(journal.play(), Play::Held);
}

/// As [`Walker`], and a list that takes nothing more is no failure.
struct Stroller;

impl ChannelOwner for Stroller {
    async fn collect(&self, journal: &ChannelJournal) {
        let _ = journal.record_position(session(A), position(1, 100));
    }

    fn report(&self, _: SaveReport) {}
}

/// What the loops and the admission ask. The brake keeps new sessions out while everybody plays,
/// a hold stops all until its countdown is over, and without a list nothing is ever stopped.
#[tokio::test(start_paused = true)]
async fn the_gates_of_the_channel_follow_the_list() {
    let off = ChannelJournal::new(false, scope(), generation(), rules(), Timing::default());
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.down_until = Some(Instant::now() + Duration::from_secs(12)));
    let gates = || (holds(Some(&journal)), lets_in(Some(&journal)));
    assert_eq!(gates(), (false, true));
    Memory::new().kill(&journal, &[A], 10).expect("kill");
    beside(&journal, &store, &owner, async {
        seconds(8).await;
        assert_eq!(gates(), (false, false), "the brake");
        seconds(3).await;
        assert_eq!(gates(), (true, false), "the hold");
        assert_eq!((holds(Some(&off)), lets_in(Some(&off))), (false, true));
        assert_eq!((holds(None), lets_in(None)), (false, true));
        seconds(3).await;
        assert_eq!(journal.play(), Play::Held, "the countdown");
        assert_eq!(gates(), (true, false));
        seconds(4).await;
        assert_eq!(gates(), (false, true));
    })
    .await;
}

/// Fighting does not notice 200 ms more for each COMMIT, nor an outage of eight seconds.
#[tokio::test(start_paused = true)]
async fn play_goes_on_with_a_slow_database_and_a_short_outage() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.latency = Duration::from_millis(200));
    let mut memory = Memory::new();
    beside(&journal, &store, &owner, async {
        for tick in 0..60_u32 {
            if tick == 12 {
                let until = Instant::now() + Duration::from_secs(8);
                store.with(|durable| durable.down_until = Some(until));
            }
            let started = Instant::now();
            memory.kill(&journal, &[A, B], 1).expect("kill");
            assert_eq!(started.elapsed(), Duration::ZERO, "no hit waits");
            assert!(matches!(journal.play(), Play::Normal | Play::Brake));
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        seconds(6).await;
    })
    .await;
    assert_eq!((store.total(A), store.total(B)), (60, 60));
}

/// Rule 3.4: exactly the refused kill, everything after it of the Characters it touched, and
/// nothing else is missing, wherever the entry stands.
#[tokio::test(start_paused = true)]
async fn one_refused_entry_takes_only_what_depends_on_it() {
    for bad in [1, 9, 20] {
        let (journal, store, owner) = (journal(), Store::default(), Owner::default());
        store.with(|durable| durable.bad_kill = Some(bad));
        let mut memory = Memory::new();
        beside(&journal, &store, &owner, async {
            for kill in 1..=20 {
                // Only the refused kill is shared, so B has nothing else to lose.
                let members: &[u8] = if kill == bad { &[A, B] } else { &[A] };
                memory.kill(&journal, members, 10).expect("kill");
            }
            seconds(10).await;
            assert_eq!(journal.ending(session(A)), Some(Ended::Over));
            assert_eq!(journal.ending(session(B)), Some(Ended::Over));
            assert_eq!(journal.ending(session(C)), None);
            assert_eq!(memory.kill(&journal, &[A], 10), Err(NotRecorded::Ended));
            memory.kill(&journal, &[C], 7).expect("C plays on");
            seconds(6).await;
        })
        .await;
        assert_eq!(store.total(A), 10 * i64::from(bad - 1), "bad {bad}");
        assert_eq!((store.total(B), store.total(C)), (0, 7), "bad {bad}");
        let characters = vec![session(A).character, session(B).character];
        assert_eq!(owner.dropped(), [(characters, usize::from(21 - bad))]);
    }
}

/// Three of them in ten minutes close the Channel for new sessions only.
#[tokio::test(start_paused = true)]
async fn repeated_refusals_close_the_channel_for_new_sessions() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    beside(&journal, &store, &owner, async {
        for seed in [A, B, C] {
            assert!(journal.accepts_sessions());
            store.with(|durable| durable.ended = Some(seed));
            memory.kill(&journal, &[seed], 10).expect("kill");
            seconds(6).await;
            assert_eq!(journal.ending(session(seed)), Some(Ended::Over));
        }
        assert!(!journal.accepts_sessions());
        assert_eq!(journal.play(), Play::Normal);
        seconds(601).await;
        assert!(journal.accepts_sessions());
    })
    .await;
    assert_eq!([A, B, C].map(|seed| store.total(seed)), [0, 0, 0]);
}

/// Two sessions of one Character: the first is saved before its release, its late values are
/// refused, and the second one starts afresh.
#[tokio::test(start_paused = true)]
async fn a_second_session_starts_after_the_first_is_saved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    beside(&journal, &store, &owner, async {
        memory.kill(&journal, &[A], 10).expect("kill");
        let second = SaveSession {
            game_session: GameSessionId::decode(&id(150)).expect("session"),
            lease_generation: 2,
            ..session(A)
        };
        assert_eq!(
            journal.record_position(second, position(1, 1)),
            Err(NotRecorded::Differs),
            "not beside the first"
        );
        let release = journal.leave(session(A), soon()).await.expect("saved");
        assert_eq!(store.total(A), 10);
        assert_eq!(
            journal.record_position(session(A), position(9, 9)),
            Err(NotRecorded::Frozen)
        );
        release.released(session(A));
        assert_eq!(
            journal.record_position(session(A), position(9, 9)),
            Err(NotRecorded::Ended)
        );
        journal
            .record_position(second, position(1, 2))
            .expect("the new session");
        assert_eq!(journal.ending(second), None);
        assert!(journal.commit_first(&[second], soon()).await.is_ok());
        // Nothing of the second session waits now. A late value of the first must still not
        // enter: its refusal would throw away what the second one plays after it.
        assert_eq!(
            journal.record_position(session(A), position(10, 9)),
            Err(NotRecorded::Ended)
        );
        journal
            .leave(session(A), soon())
            .await
            .expect("nothing waits")
            .released(session(A));
        assert_eq!(journal.ending(second), None, "a late release of the first");
        journal
            .record_position(second, position(2, 3))
            .expect("the new session plays on");
    })
    .await;
}

/// A replaced owner throws its list away and disconnects everybody.
#[tokio::test(start_paused = true)]
async fn a_replaced_owner_writes_nothing_more() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.faults = [Fault::LostRight].into());
    let mut memory = Memory::new();
    memory.kill(&journal, &[A], 10).expect("kill");
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let end = journal.run(&store, &owner, &sequencer, &shutdown).await;
    assert_eq!(end, RunEnd::LostRight);
    assert_eq!(journal.ending(session(C)), Some(Ended::LostRight));
    assert_eq!(memory.kill(&journal, &[B], 10), Err(NotRecorded::Closed));
    assert!(journal.commit_first(&[session(B)], soon()).await.is_err());
    assert_eq!(
        (store.total(A), store.with(|durable| durable.sends)),
        (0, 1)
    );
}

/// A newer owner took the scope before the first save: the saver stops instead of asking again.
#[tokio::test(start_paused = true)]
async fn a_saver_that_starts_after_a_newer_owner_stops() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.replaced = true);
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let run = journal.run(&store, &owner, &sequencer, &shutdown);
    let end = tokio::time::timeout(Duration::from_secs(1), run).await;
    assert_eq!(end.expect("it does not go on"), RunEnd::LostRight);
    assert!(
        owner.with(|reports| reports.contains(&SaveReport::LostRight { site: "unknown" })),
        "never silent"
    );
    assert_eq!(journal.ending(session(A)), Some(Ended::LostRight));
}

/// Rule 3.5: a planned stop saves everything, or tells that it could not within its time.
#[tokio::test(start_paused = true)]
async fn a_planned_stop_saves_the_list_or_says_so() {
    for (down, expected) in [(20, RunEnd::Saved), (90, RunEnd::Unsaved(1))] {
        let (journal, store, owner) = (journal(), Store::default(), Owner::default());
        let until = Instant::now() + Duration::from_secs(down);
        store.with(|durable| durable.down_until = Some(until));
        let mut memory = Memory::new();
        memory.kill(&journal, &[A], 10).expect("kill");
        let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
        shutdown.cancel();
        let end = journal.run(&store, &owner, &sequencer, &shutdown).await;
        assert_eq!(end, expected);
        assert_eq!(memory.kill(&journal, &[A], 10), Err(NotRecorded::Closed));
        assert_eq!(store.total(A) == 10, expected == RunEnd::Saved);
    }
}

/// The saver leaves the revision queue of a Character usable for the next writer.
#[tokio::test(start_paused = true)]
async fn the_revision_queue_is_free_after_a_save() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let mut memory = Memory::new();
    memory.kill(&journal, &[A, B], 10).expect("kill");
    let held = sequencer.acquire(session(B).character).await;
    tokio::select! {
        biased;
        end = journal.run(&store, &owner, &sequencer, &shutdown) => {
            unreachable!("the saver ended with {end:?}")
        }
        () = async {
            seconds(6).await;
            assert_eq!(store.total(A), 0, "the save waits for its turn");
            drop(held);
            seconds(1).await;
            assert_eq!(store.total(A), 10);
            assert!(sequencer.try_acquire(session(A).character).is_some());
        } => {}
    }
}

/// A defect of a caller: it holds a revision slot while it waits for the save. Both waits end. The
/// caller is refused, the saver names the Character, and the same save goes out afterwards.
#[tokio::test(start_paused = true)]
async fn a_slot_held_during_a_commit_first_blocks_nobody_for_ever() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let mut memory = Memory::new();
    memory.kill(&journal, &[A, B], 10).expect("kill");
    let held = sequencer.acquire(session(B).character).await;
    tokio::select! {
        biased;
        end = journal.run(&store, &owner, &sequencer, &shutdown) => {
            unreachable!("the saver ended with {end:?}")
        }
        () = async {
            let refused = journal.commit_first(&[session(B)], soon()).await.err();
            assert_eq!(refused, Some(NotReady::TryAgain));
            seconds(4).await;
            let blocked = SaveReport::Blocked {
                character: session(B).character,
                unsaved: 1,
            };
            assert!(owner.with(|reports| reports.contains(&blocked)));
            drop(held);
            seconds(1).await;
            assert_eq!((store.total(A), store.total(B)), (10, 10));
            assert_eq!(store.with(|durable| durable.number), 1, "one save");
        } => {}
    }
}

/// Ten potions of one stack are ten transactions in their order, and all of them follow each other
/// in one round. The kill after each of them goes with it.
#[tokio::test(start_paused = true)]
async fn item_actions_are_saved_one_by_one_in_the_order_of_play() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    load(&journal, A);
    beside(&journal, &store, &owner, async {
        for number in 1..=10 {
            act(&journal, number, A, &[50]).expect("potion");
            memory.kill(&journal, &[A, B], 1).expect("kill");
        }
        assert_eq!(store.with(|durable| durable.sends), 0, "nobody waited");
        assert_eq!(
            journal.carried(session(A)).as_deref(),
            Some(&inventory(10)),
            "memory shows the last action at once"
        );
        seconds(6).await;
    })
    .await;
    store.with(|durable| {
        assert_eq!(durable.items, (1..=10).map(id).collect::<Vec<_>>());
        assert_eq!(durable.sends, 10, "the same stack twice ends a group");
        assert_eq!(durable.number, 10);
    });
    assert_eq!((store.total(A), store.total(B)), (10, 10));
}

/// A drops an item and B picks it up. Whatever a crash leaves, B never has it while A still does.
#[tokio::test(start_paused = true)]
async fn a_pickup_is_never_durable_without_the_drop_before_it() {
    for fault in [Fault::NotSent, Fault::LostBefore, Fault::LostAfter] {
        for at_send in 0..3 {
            for crash_after_ms in (4_800..7_000).step_by(100) {
                let (journal, store, owner) = (journal(), Store::default(), Owner::default());
                store.with(|durable| {
                    durable.latency = Duration::from_millis(200);
                    durable.faults = vec![fault; at_send].into();
                });
                load(&journal, A);
                load(&journal, B);
                act(&journal, 1, A, &[50, 60]).expect("drop");
                act(&journal, 2, B, &[50, 61]).expect("pickup");
                let crash = Duration::from_millis(crash_after_ms);
                let crashed =
                    tokio::time::timeout(crash, beside(&journal, &store, &owner, seconds(60)));
                assert!(crashed.await.is_err());
                let durable = store.with(|durable| durable.items.clone());
                assert!(
                    [id(1), id(2)].starts_with(&durable),
                    "{fault:?} at {at_send}, crash after {crash_after_ms} ms: {durable:?}"
                );
            }
        }
    }
}

/// The COMMIT got no answer but took effect. The second send finds the item changed by the action
/// itself, because it looked for the receipt too early. The third send finds the receipt.
#[tokio::test(start_paused = true)]
async fn a_refusal_after_an_unknown_commit_drops_nothing() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.faults = [Fault::LostAfter, Fault::Refused].into());
    load(&journal, A);
    act(&journal, 1, A, &[50]).expect("potion");
    act(&journal, 2, A, &[50]).expect("potion");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1), id(2)]);
    assert!(owner.dropped().is_empty());
    assert_eq!(journal.ending(session(A)), None);
}

/// The database refuses the drop of A for good. The pickup of the same item by B goes with it, and
/// so does what B did afterwards. C shares nothing with them and is saved.
#[tokio::test(start_paused = true)]
async fn a_refused_item_action_takes_everything_that_depends_on_it() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(1)));
    let mut memory = Memory::new();
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    memory.kill(&journal, &[A, B], 5).expect("kill before");
    act(&journal, 1, A, &[50]).expect("drop");
    act(&journal, 2, C, &[70]).expect("independent");
    act(&journal, 3, B, &[50, 61]).expect("pickup of the same item");
    memory.kill(&journal, &[B], 5).expect("kill of B after it");
    act(&journal, 4, C, &[70]).expect("independent");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(2), id(4)]);
    assert_eq!((store.total(A), store.total(B)), (5, 5));
    let lost = vec![session(A).character, session(B).character];
    assert_eq!(owner.dropped(), [(lost, 3)]);
    for actor in [A, B] {
        assert_eq!(journal.ending(session(actor)), Some(Ended::Over));
        assert!(journal.carried(session(actor)).is_none());
    }
    assert_eq!(journal.ending(session(C)), None);
    assert!(journal.carried(session(C)).is_some());
}

/// One round of a full Channel is a handful of transactions, although kills, steps and potions
/// follow each other without order.
#[tokio::test(start_paused = true)]
async fn a_full_channel_is_saved_in_a_few_groups() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    let player = |number: u8| {
        let (mut character, mut game_session) = (id(number), id(number));
        (character[0], game_session[0]) = (201, 202);
        SaveSession {
            character: CharacterId::from_bytes(character).expect("character"),
            game_session: GameSessionId::decode(&game_session).expect("session"),
            lease_generation: 1,
        }
    };
    for number in 1..=200 {
        let session = player(number);
        let read = journal
            .begin_carried_read(session)
            .expect("nothing unsaved");
        assert!(journal.keep_carried(read, Arc::new(inventory(0))));
        let from = journal.carried(session).expect("loaded");
        let potion = QueuedItem {
            session,
            ..item(number, A, &[number])
        };
        journal
            .record_item(potion, &from, inventory(1))
            .expect("potion");
        journal
            .record_position(session, position(1, i32::from(number)))
            .expect("step");
        if number % 4 == 0 {
            memory.kill(&journal, &[A, B], 1).expect("kill");
        }
    }
    beside(&journal, &store, &owner, seconds(6)).await;
    store.with(|durable| {
        assert_eq!(durable.items, (1..=200).map(id).collect::<Vec<_>>());
        assert_eq!(durable.positions.len(), 200);
        assert_eq!(durable.groups, [64, 64, 64, 8], "no group is too long");
    });
    assert_eq!(store.total(A), 50);
}

/// What one transaction can prove only once waits for the next group: the same stack, and the
/// equipment of one Character. Whoever shares nothing with it does not wait.
#[tokio::test(start_paused = true)]
async fn a_group_changes_nothing_twice() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    load(&journal, B);
    act(&journal, 1, A, &[50]).expect("potion");
    act(&journal, 2, A, &[51]).expect("another stack");
    act(&journal, 3, A, &[50]).expect("the first stack again");
    act(&journal, 4, B, &[52]).expect("potion");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(
        store.with(|durable| std::mem::take(&mut durable.groups)),
        [3, 1]
    );
    assert_eq!(
        store.with(|durable| durable.items.clone()),
        [1, 2, 4, 3].map(id)
    );

    let worn = |number, actor, stack| {
        let from = journal.carried(session(actor)).expect("loaded");
        let used = item(number, actor, &[stack]).changing_equipment();
        journal.record_item(used, &from, inventory(u16::from(number)))
    };
    worn(5, A, 60).expect("worn");
    worn(6, B, 61).expect("worn by another");
    worn(7, A, 62).expect("worn");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(store.with(|durable| durable.groups.clone()), [2, 1]);
}

/// The saver takes the spell lane once for all actions that need it. What the same Character did
/// before and after them goes out in saves without the lane, in the same order and round.
#[tokio::test(start_paused = true)]
async fn actions_under_the_spell_lane_share_a_save_of_their_own() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    load(&journal, A);
    let lane = SpellLane::for_scope(scope());
    let loot = |number, stack| {
        let from = journal.carried(session(A)).expect("loaded");
        let taken = item(number, A, &[stack]).under_lane(lane.clone());
        journal.record_item(taken, &from, inventory(u16::from(number)))
    };
    act(&journal, 1, A, &[50]).expect("potion");
    act(&journal, 2, A, &[51]).expect("rune");
    loot(3, 52).expect("loot");
    loot(4, 53).expect("loot");
    memory.kill(&journal, &[A, B], 1).expect("kill");
    act(&journal, 5, A, &[54]).expect("potion");
    beside(&journal, &store, &owner, seconds(6)).await;
    store.with(|durable| {
        assert_eq!(durable.items, (1..=5).map(id).collect::<Vec<_>>());
        assert_eq!(durable.groups, [2, 2, 1]);
        assert_eq!(durable.sends, 3);
    });
}

/// Loot, drops, pickups and corpses of many players do not cut the groups of the others: one save
/// under the lane and one without it. A step fits both, a kill only the second.
#[tokio::test(start_paused = true)]
async fn a_mixed_round_is_one_save_under_the_lane_and_one_without() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let mut memory = Memory::new();
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    open(&journal, &[83, 84]);
    drop_on(&journal, (1, A, 60), 1);
    act(&journal, 2, B, &[50]).expect("potion");
    take_now(&journal, 3, A, 83).expect("loot");
    act(&journal, 4, C, &[51]).expect("rune");
    drop_on(&journal, (5, A, 61), 1);
    journal
        .record_position(session(A), position(1, 100))
        .expect("step");
    memory.kill(&journal, &[C], 5).expect("kill");
    beside(&journal, &store, &owner, seconds(6)).await;
    store.with(|durable| {
        assert_eq!(durable.items, [1, 3, 5, 2, 4].map(id));
        assert_eq!(durable.groups, [3, 2]);
        assert_eq!(durable.positions[&session(A).character], 100);
        assert_eq!(durable.number, 2, "both had plain entries");
    });
    assert_eq!(store.total(C), 5);
}

/// One loot in the middle of a group is refused. The others of the group are saved, and only what
/// depends on it goes.
#[tokio::test(start_paused = true)]
async fn a_refused_loot_in_a_group_drops_only_what_depends_on_it() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(2)));
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    drop_on(&journal, (1, A, 60), 1);
    let from = journal.carried(session(B)).expect("loaded");
    let loot = item(2, B, &[85, 90])
        .changing_only(vec![id(85)])
        .under_lane(SpellLane::for_scope(scope()));
    journal
        .record_item(loot, &from, inventory(2))
        .expect("refused later");
    drop_on(&journal, (3, C, 61), 1);
    act(&journal, 4, B, &[52]).expect("of the same Character");
    pick_up_on(&journal, (5, A, 61)).expect("what C dropped");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(
        store.with(|durable| durable.items.clone()),
        [1, 3, 5].map(id)
    );
    assert_eq!(owner.dropped(), [(vec![session(B).character], 2)]);
    assert_eq!(journal.ending(session(A)), None);
    assert_eq!(journal.ending(session(C)), None);
}

/// The answer to a group of Ground and corpse actions is lost. The same group goes out again and
/// takes effect once, and the pickup of a drop in it follows behind.
#[tokio::test(start_paused = true)]
async fn an_unknown_commit_of_a_group_under_the_lane_is_settled_as_a_whole() {
    for fault in [Fault::LostBefore, Fault::LostAfter] {
        let (journal, store, owner) = (journal(), Store::default(), Owner::default());
        store.with(|durable| durable.faults = [fault].into());
        for actor in [A, B, C] {
            load(&journal, actor);
        }
        slay(&journal, (1, A), &[81]).expect("a kill");
        drop_on(&journal, (2, B, 60), 1);
        journal
            .record_position(session(C), position(1, 100))
            .expect("step");
        pick_up_on(&journal, (3, C, 60)).expect("pickup");
        take_now(&journal, 4, B, 81).expect("loot");
        beside(&journal, &store, &owner, seconds(6)).await;
        store.with(|durable| {
            assert_eq!(durable.items, [1, 2, 3, 4].map(id), "{fault:?}");
            assert_eq!(durable.groups, [2, 2, 2], "{fault:?}: unchanged");
            assert_eq!(durable.number, 1, "{fault:?}");
        });
        assert!(owner.dropped().is_empty());
        assert!(journal.unsaved_pickups().is_empty());
    }
}

/// A command asks for a revision slot while it holds the lane. So the saver never asks for the
/// lane while it has a slot, or both would wait for ever.
#[tokio::test(start_paused = true)]
async fn an_action_under_the_spell_lane_needs_no_revision_slot() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    load(&journal, A);
    let from = journal.carried(session(A)).expect("loaded");
    let taken = item(1, A, &[50]).under_lane(SpellLane::for_scope(scope()));
    journal
        .record_item(taken, &from, inventory(1))
        .expect("loot");
    let _held = sequencer.acquire(session(A).character).await;
    tokio::select! {
        biased;
        end = journal.run(&store, &owner, &sequencer, &shutdown) => {
            unreachable!("the saver ended with {end:?}")
        }
        () = seconds(6) => {}
    }
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1)]);
}

struct Steps;

impl BuildFormula for Steps {
    fn required(&self, _: &str, _: usize, _: u16) -> Option<u64> {
        Some(1_000)
    }

    fn digest(&self) -> [u8; 32] {
        [1; 32]
    }

    fn content_revision(&self) -> &str {
        "content-1"
    }
}

/// Sword tries from `from` to `to`, and one minute of hunting.
fn tries(seed: u8, (from, to): (u64, u64), minutes: u16) -> TrainingChange {
    let build = |tries| {
        let mut skills = [(10, 0); 7];
        skills[2] = (10, tries);
        DurableBuildState::new("knight", (0, 0), skills).expect("build")
    };
    TrainingChange::new(
        BuildOccurrence::from_bytes(id(seed)).expect("occurrence"),
        build(from),
        build(to),
        (minutes, minutes - 1),
        &Steps,
    )
    .expect("training")
}

/// A writer of tries or stamina outside the list asks whether the stored build is behind memory.
/// It is until the save, whose COMMIT was not answered at first, and only for that player.
#[tokio::test(start_paused = true)]
async fn unsaved_training_is_known_until_it_is_saved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.faults = [Fault::LostAfter].into());
    let trained = |actor| journal.owes_training(session(actor).game_session);
    load(&journal, A);
    act(&journal, 1, A, &[50]).expect("potion");
    assert!(!trained(A), "an item is not training");
    journal
        .record_training(session(A), tries(60, (0, 5), 100))
        .expect("tries");
    journal
        .record_training(session(A), tries(61, (5, 9), 99))
        .expect("more tries");
    assert!(trained(A));
    assert!(!trained(B));
    beside(&journal, &store, &owner, seconds(6)).await;
    assert!(!trained(A));
    assert_eq!(store.with(|durable| durable.number), 1, "written once");
    assert_eq!(owner.dropped(), []);
}

/// An equip is planned from the revision of the gear and from the level that its save will find. A
/// save writes its item actions first, so an unsaved level is not there yet.
#[tokio::test(start_paused = true)]
async fn an_unsaved_gear_and_an_unsaved_level_are_known_until_they_are_saved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let gear = |actor| journal.changes_gear(session(actor).game_session);
    let level = |actor| journal.owes_level(session(actor).game_session);
    for actor in [A, B] {
        load(&journal, actor);
        act(&journal, actor, actor, &[50 + actor]).expect("potion");
    }
    assert!(!gear(A), "a potion changes no gear");
    let from = journal.carried(session(A)).expect("carried");
    journal
        .record_item(item(9, A, &[60]).changing_equipment(), &from, inventory(9))
        .expect("helmet");
    assert!(gear(A) && !gear(B));
    assert!(!level(A));
    let mut memory = Memory::new();
    memory.kill(&journal, &[A, B], 999).expect("kill");
    assert!(!level(A) && !level(B), "no level gained");
    memory.kill(&journal, &[B], 1).expect("kill");
    assert!(level(B) && !level(A));
    beside(&journal, &store, &owner, seconds(6)).await;
    assert!(!gear(A) && !level(B));
    assert_eq!(owner.dropped(), []);
}

/// One member of a group is refused. What came before it and what shares nothing with it is saved.
#[tokio::test(start_paused = true)]
async fn a_refused_member_drops_only_what_depends_on_it() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(2)));
    let mut memory = Memory::new();
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    act(&journal, 1, A, &[50]).expect("before");
    act(&journal, 2, B, &[60]).expect("refused");
    act(&journal, 3, C, &[70]).expect("independent");
    act(&journal, 4, B, &[61]).expect("of the same Character");
    memory.kill(&journal, &[A], 5).expect("independent");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1), id(3)]);
    assert_eq!(store.total(A), 5);
    assert_eq!(owner.dropped(), [(vec![session(B).character], 2)]);
    let kinds = Kinds {
        items: 2,
        ..Kinds::default()
    };
    assert!(owner.with(|reports| reports.iter().any(
        |report| matches!(report, SaveReport::Dropped { kinds: found, .. } if *found == kinds)
    )));
    assert_eq!(journal.ending(session(A)), None);
}

/// A bad kill in a group is refused without a name. The potion that its Character drank before it
/// is saved.
#[tokio::test(start_paused = true)]
async fn a_refused_kill_leaves_the_items_before_it() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_kill = Some(2));
    let mut memory = Memory::new();
    load(&journal, A);
    load(&journal, C);
    act(&journal, 1, A, &[50]).expect("before");
    memory.kill(&journal, &[A], 10).expect("before");
    act(&journal, 2, A, &[51]).expect("before");
    memory.kill(&journal, &[A], 10).expect("refused");
    act(&journal, 3, C, &[70]).expect("independent");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(
        store.with(|durable| durable.items.clone()),
        [id(1), id(2), id(3)]
    );
    assert_eq!(store.total(A), 10);
    assert_eq!(owner.dropped(), [(vec![session(A).character], 1)]);
}

/// The gate of this test's own owner, because all tests of a process share the map.
fn gate(seed: u8) -> ExperienceGate {
    let node = crate::foundation::NodeId::decode(&id(seed)).expect("node");
    ExperienceGate::of_owner(
        crate::durability::runtime_scope_assignment::NodeRegistrationFact::new(node, 1),
    )
}

const fn point(level: u32, total: i64) -> ExperiencePoint {
    ExperiencePoint { level, total }
}

/// The level and total in memory go on from kill to kill, hold until the save, and are read again
/// from the store after a refused save.
#[tokio::test(start_paused = true)]
async fn the_experience_in_memory_is_that_of_the_save_or_none() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let gate = gate(0xb1);
    let characters = [A, B].map(|seed| session(seed).character);
    let slay = |sequence, members: &[u8], amount, from: ExperiencePoint| {
        let starts: Vec<_> = members
            .iter()
            .map(|seed| (session(*seed).character, from))
            .collect();
        journal.record_kill(kill(sequence, members, amount), &starts, Some(gate))
    };
    let start = point(1, 0);
    assert!(slay(1, &[A, B], 600, start).is_err(), "nobody read it yet");
    assert_eq!(journal.lock().expect("on").unsaved(), 0);
    for character in characters {
        assert!(gate.begin_read(character).keep(start));
    }
    slay(1, &[A, B], 600, start).expect("kill");
    // Only one of the two members starts from what memory has. Nothing is taken from either.
    slay(2, &[B], 100, point(1, 600)).expect("kill");
    assert!(slay(3, &[A, B], 1, point(1, 600)).is_err());
    assert_eq!(gate.unsaved_point(characters[0]), Some(point(1, 600)));
    assert_eq!(gate.unsaved_point(characters[1]), Some(point(1, 700)));
    slay(4, &[A], 400, point(1, 600)).expect("a level");
    assert_eq!(gate.point(characters[0]), Some(point(2, 1_000)));
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!((store.total(A), store.total(B)), (1_000, 700));
    assert_eq!(gate.unsaved_point(characters[0]), None);
    assert_eq!(gate.point(characters[0]), Some(point(2, 1_000)));

    store.with(|durable| durable.bad_kill = Some(5));
    slay(5, &[B], 9, point(1, 700)).expect("kill");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(gate.point(characters[1]), None, "read it again");
    assert_eq!(gate.point(characters[0]), Some(point(2, 1_000)));
}

/// A list has one set of rules. The first kill brings it, and a kill with others is written at
/// once.
#[test]
fn a_list_keeps_the_rules_of_its_first_kill() {
    let journal = ChannelJournal::new(true, scope(), generation(), None, Timing::default());
    let first = rules().expect("rules");
    let known = journal.rules_like(&first).expect("the first rules");
    let again = journal
        .rules_like(&rules().expect("rules"))
        .expect("the same content for another session");
    assert!(Arc::ptr_eq(&known, &again));
    let other: Arc<dyn ExperienceRules> = Arc::new(OtherReward(first));
    assert!(journal.rules_like(&other).is_none());
}

/// The same table with another reward revision.
struct OtherReward(Arc<dyn ExperienceRules>);

impl ExperienceRules for OtherReward {
    fn award(
        &self,
        from: ExperiencePoint,
        amount: i64,
    ) -> Result<ExperiencePoint, crate::durability::character_progression::CharacterProgressionError>
    {
        self.0.award(from, amount)
    }

    fn digest(
        &self,
    ) -> Result<[u8; 32], crate::durability::character_progression::CharacterProgressionError> {
        self.0.digest()
    }

    fn context(&self) -> &ProgressionRevisionContext<String> {
        self.0.context()
    }

    fn policy_revision(&self) -> &str {
        self.0.policy_revision()
    }

    fn reward_revision(&self) -> &'static str {
        "reward-2"
    }
}

/// The answer to a group is lost. The same group goes out again and takes effect once, with a
/// batch in it and without one.
#[tokio::test(start_paused = true)]
async fn an_unknown_commit_of_a_group_is_settled_as_a_whole() {
    for fault in [Fault::LostBefore, Fault::LostAfter] {
        for with_kill in [false, true] {
            let (journal, store, owner) = (journal(), Store::default(), Owner::default());
            store.with(|durable| durable.faults = [fault, Fault::NotSent].into());
            let mut memory = Memory::new();
            for actor in [A, B, C] {
                load(&journal, actor);
                act(&journal, actor, actor, &[50 + actor]).expect("potion");
            }
            if with_kill {
                memory.kill(&journal, &[A], 10).expect("kill");
            }
            beside(&journal, &store, &owner, seconds(6)).await;
            store.with(|durable| {
                assert_eq!(durable.items, [id(1), id(2), id(3)], "{fault:?}");
                assert_eq!(durable.groups, [3, 3, 3], "{fault:?}: unchanged");
            });
            assert_eq!(store.total(A), if with_kill { 10 } else { 0 });
            assert!(owner.dropped().is_empty());
        }
    }
}

/// A group that does not end within its time is sent in smaller ones, but never while the answer
/// of one of its COMMITs is missing.
#[tokio::test(start_paused = true)]
async fn a_group_that_is_too_slow_becomes_smaller() {
    for (first, expected) in [
        (None, vec![4, 4, 4, 2, 2]),
        (Some(Fault::LostBefore), vec![4, 4, 4, 4, 4]),
    ] {
        let (journal, store, owner) = (journal(), Store::default(), Owner::default());
        let slow = [Fault::NotSent; 3];
        store.with(|durable| durable.faults = first.into_iter().chain(slow).collect());
        load(&journal, A);
        for number in 1..=4 {
            act(&journal, number, A, &[50 + number]).expect("potion");
        }
        beside(&journal, &store, &owner, seconds(10)).await;
        store.with(|durable| {
            assert_eq!(durable.groups, expected);
            assert_eq!(durable.items, (1..=4).map(id).collect::<Vec<_>>());
        });
    }
}

/// The list keeps to the configured number of item actions, and counts what it did.
#[tokio::test(start_paused = true)]
async fn the_size_of_a_group_is_a_setting() {
    for (group_items, groups) in [(1, vec![1; 4]), (3, vec![3, 1]), (64, vec![4])] {
        let timing = Timing {
            group_items,
            ..Timing::default()
        };
        let journal = ChannelJournal::new(true, scope(), generation(), rules(), timing);
        let (store, owner) = (Store::default(), Owner::default());
        load(&journal, A);
        for number in 1..=4 {
            act(&journal, number, A, &[50 + number]).expect("potion");
        }
        let count = u64::try_from(groups.len()).expect("a few");
        for x in 1..=3 {
            journal
                .record_position(session(A), position(1, x))
                .expect("position");
        }
        let waiting = journal.take_figures().expect("on");
        assert_eq!((waiting.produced, waiting.saved), (5, 0), "one position");
        beside(&journal, &store, &owner, seconds(10)).await;
        assert_eq!(store.with(|durable| durable.groups.clone()), groups);
        let done = journal.take_figures().expect("on");
        assert_eq!((done.produced, done.saved, done.groups), (0, 5, count));
        assert_eq!(done.oldest, Duration::ZERO);
        assert!(done.lag.percentile(99) >= Duration::from_secs(4));
    }
}

/// The members are slow. The group ends behind the third one with what stood in the list up to
/// there, and the rest goes out next, also when the answer of the COMMIT is lost.
#[tokio::test(start_paused = true)]
async fn a_group_ends_when_its_time_is_over() {
    for (fault, groups) in [
        (None, vec![5, 2]),
        (Some(Fault::LostBefore), vec![5, 5, 2]),
        (Some(Fault::LostAfter), vec![5, 5, 2]),
    ] {
        // Without a kill the first save has no number, and its receipts tell what was saved.
        for with_kills in [true, false] {
            let (journal, store, owner) = (journal(), Store::default(), Owner::default());
            store.with(|durable| {
                durable.item_takes = Duration::from_millis(20);
                durable.faults = fault.into_iter().collect();
            });
            let mut memory = Memory::new();
            load(&journal, A);
            for number in 1..=5 {
                act(&journal, number, A, &[50 + number]).expect("potion");
                if with_kills && (number == 2 || number == 4) {
                    memory.kill(&journal, &[A, B], 10).expect("kill");
                }
            }
            journal
                .record_position(session(A), position(1, 100))
                .expect("position");
            let first = beside(&journal, &store, &owner, async {
                while store.with(|durable| durable.items.is_empty()) {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                let kills = store.with(|durable| durable.deaths.len());
                let first = store.with(|durable| (durable.items.clone(), durable.positions.len()));
                seconds(8).await;
                (first, kills)
            })
            .await;
            let expected = ((vec![id(1), id(2), id(3)], 0), usize::from(with_kills));
            assert_eq!(first, expected, "{fault:?}: nothing from behind the third");
            store.with(|durable| {
                assert_eq!(durable.items, (1..=5).map(id).collect::<Vec<_>>());
                assert_eq!(durable.groups, groups, "{fault:?}");
                assert_eq!(durable.positions[&session(A).character], 100);
                assert_eq!(durable.number, if with_kills { 2 } else { 1 });
            });
            assert_eq!(store.total(A), if with_kills { 20 } else { 0 });
            assert!(owner.dropped().is_empty());
        }
    }
}

/// New item actions stop at the brake, three seconds before the hold. Fighting goes on.
#[tokio::test(start_paused = true)]
async fn the_brake_stops_item_actions_first() {
    let journal = journal();
    let mut memory = Memory::new();
    load(&journal, A);
    act(&journal, 1, A, &[50]).expect("potion");
    seconds(8).await;
    assert_eq!(act(&journal, 2, A, &[50]), Err(NotRecorded::Brake));
    assert_eq!(memory.kill(&journal, &[A], 5), Ok(()));
    seconds(3).await;
    assert_eq!(act(&journal, 3, A, &[50]), Err(NotRecorded::Held));
}

/// The carried items in memory and the list move together, and memory is never filled from a
/// database that is behind.
#[tokio::test(start_paused = true)]
async fn carried_items_are_read_only_when_nothing_is_unsaved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    let stale = journal.carried(session(A)).expect("loaded");
    act(&journal, 1, A, &[50]).expect("potion");
    assert_eq!(
        journal.record_item(item(2, A, &[50]), &stale, inventory(2)),
        Err(NotRecorded::Differs),
        "planned from what is no longer true"
    );
    assert_eq!(
        act(&journal, 1, A, &[50]),
        Err(NotRecorded::Differs),
        "one action enters once"
    );
    assert!(journal.begin_carried_read(session(A)).is_none());
    beside(&journal, &store, &owner, async {
        assert!(journal.items_saved(&[session(A)], &[], soon()).await);
        assert_eq!(store.with(|durable| durable.items.len()), 1);
        // A trade freezes A. Nothing is read meanwhile, and it is read again afterwards.
        let trade = journal
            .commit_first(&[session(A)], soon())
            .await
            .expect("free");
        assert_eq!(act(&journal, 3, A, &[50]), Err(NotRecorded::Frozen));
        assert!(journal.begin_carried_read(session(A)).is_none());
        drop(trade);
        assert!(journal.carried(session(A)).is_none());
        let read = journal.begin_carried_read(session(A)).expect("saved");
        journal.forget_carried(session(A).character);
        assert!(
            !journal.keep_carried(read, Arc::new(inventory(7))),
            "a writer came between"
        );
    })
    .await;
}

/// A shot changes nothing that the copy of the carried items names, so the copy stays and is read
/// again before the shot is saved. The shot is still an unsaved action for every writer.
#[tokio::test(start_paused = true)]
async fn a_shot_stands_beside_the_carried_items() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let own = session(A).game_session;
    let shot = |number| item(number, A, &[70, 71]).beside_the_carried();
    load(&journal, A);
    let before = journal.carried(session(A)).expect("loaded");
    assert_eq!(
        journal.record_beside(item(1, A, &[70, 71])),
        Err(NotRecorded::Differs),
        "another action needs the copy"
    );
    journal.record_beside(shot(1)).expect("first");
    journal.record_beside(shot(2)).expect("second");
    let after = journal.carried(session(A)).expect("still known");
    assert!(Arc::ptr_eq(&before, &after));
    journal.forget_carried(session(A).character);
    load(&journal, A);

    assert!(journal.write_carried(own, Unsaved::RefuseAny).is_none());
    assert!(
        journal
            .write_carried(own, Unsaved::OvertakeAllBut(&[id(70)]))
            .is_none(),
        "the stack of the shots"
    );
    let other = journal.write_carried(own, Unsaved::OvertakeAllBut(&[id(72)]));
    assert!(other.is_some(), "another stack");
    assert_eq!(
        journal.record_beside(shot(3)),
        Err(NotRecorded::Differs),
        "the server writes"
    );
    drop(other);
    load(&journal, A);
    act(&journal, 4, A, &[50]).expect("a potion after it");
    assert!(
        journal.begin_carried_read(session(A)).is_none(),
        "the potion is in the copy alone"
    );
    beside(&journal, &store, &owner, async {
        assert!(journal.items_saved(&[session(A)], &[], soon()).await);
    })
    .await;
    assert_eq!(store.with(|durable| durable.items.len()), 3);
}

/// The place of a player is in the list nearly all the time. What they carry is read without it.
#[tokio::test(start_paused = true)]
async fn a_read_of_what_is_carried_waits_for_item_actions_alone() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    journal
        .record_position(session(A), position(1, 100))
        .expect("a step");
    let now = Instant::now();
    assert!(journal.carried_saved(session(A), now).await, "no item");
    assert!(!journal.items_saved(&[session(A)], &[], now).await);
    load(&journal, A);
    act(&journal, 1, A, &[50]).expect("potion");
    assert!(!journal.carried_saved(session(A), now).await);
    beside(&journal, &store, &owner, async {
        assert!(journal.carried_saved(session(A), soon()).await);
    })
    .await;
    assert_eq!(store.with(|durable| durable.items.len()), 1);
}

/// Between the save that a stored command waits for and its end no shot is recorded: the command
/// may move the quiver.
#[tokio::test(start_paused = true)]
async fn no_shot_comes_under_a_stored_command() {
    let journal = journal();
    let own = session(A).game_session;
    let shot = |number, actor| item(number, actor, &[70 + actor]).beside_the_carried();
    journal.begin_command(own);
    assert_eq!(journal.record_beside(shot(1, A)), Err(NotRecorded::Differs));
    journal
        .record_beside(shot(2, B))
        .expect("B gave no command");
    journal.end_command(own);
    journal
        .record_beside(shot(1, A))
        .expect("the command is over");
}

/// A clock of the server writes what the player carries. It never overtakes an action that the
/// player was shown, and no action is planned from what it changes.
#[tokio::test(start_paused = true)]
async fn a_writer_of_the_server_stands_back_for_unsaved_actions() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let own = session(A).game_session;
    load(&journal, A);
    load(&journal, B);
    act(&journal, 1, A, &[50]).expect("potion");
    assert!(
        journal
            .write_carried(own, Unsaved::RefuseItems(&[id(50)]))
            .is_none()
    );
    assert!(journal.write_carried(own, Unsaved::RefuseAny).is_none());
    assert!(
        journal
            .write_carried(session(B).game_session, Unsaved::RefuseAny)
            .is_some(),
        "B has nothing unsaved"
    );
    beside(&journal, &store, &owner, async {
        // The refusal asked for the save, so nobody waits for the clock of the list.
        let started = Instant::now();
        while journal.write_carried(own, Unsaved::RefuseAny).is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(started.elapsed() < Duration::from_secs(1), "an early save");
        let slow = journal.begin_carried_read(session(A)).expect("saved");
        let write = journal.write_carried(own, Unsaved::RefuseItems(&[id(50)]));
        assert!(write.is_some());
        assert!(!journal.keep_carried(slow, Arc::new(inventory(0))));
        assert!(journal.begin_carried_read(session(A)).is_none());
        // Two writers at once: the first that ends does not open the way.
        drop(journal.write_carried(own, Unsaved::Overtake));
        assert!(journal.begin_carried_read(session(A)).is_none());
        drop(write);
        load(&journal, A);
        act(&journal, 2, A, &[50]).expect("the next potion");
    })
    .await;
}

/// Shots, imbuement ticks and worn time change nothing that the copy holds. The next potion needs no
/// read after them; it needs one after a write that says nothing.
#[tokio::test(start_paused = true)]
async fn a_write_that_leaves_the_copy_as_it_is_costs_no_read() {
    let journal = journal();
    let own = session(A).game_session;
    let write = |unsaved: Unsaved<'_>| journal.write_carried(own, unsaved).expect("free");
    load(&journal, A);
    let shown = journal.carried(session(A)).expect("known");
    let same = || {
        journal
            .carried(session(A))
            .is_some_and(|carried| Arc::ptr_eq(&shown, &carried))
    };

    let shot = write(Unsaved::Overtake);
    assert!(same(), "the player goes on while a shot is paid");
    shot.changed_only(id(90));
    assert!(same(), "arrows of a quiver are not in the copy");

    let clock = write(Unsaved::RefuseItems(&[id(90)]));
    assert!(journal.carried(session(A)).is_none(), "nobody plans now");
    let other = write(Unsaved::RefuseAny);
    clock.left_as_known();
    assert!(
        journal.carried(session(A)).is_none(),
        "the other still writes"
    );
    other.left_as_known();
    assert!(same());

    // One of two writers does not know what it did.
    let (known, unknown) = (write(Unsaved::RefuseAny), write(Unsaved::Overtake));
    drop(unknown);
    known.left_as_known();
    assert!(journal.carried(session(A)).is_none());

    // The copy that waits is dropped with every other.
    load(&journal, A);
    let clock = write(Unsaved::RefuseAny);
    journal.forget_carried(session(A).character);
    clock.left_as_known();
    assert!(journal.carried(session(A)).is_none());

    let mut spear = inventory(0);
    spear.equipment.push(InventoryItem {
        item_instance_id: id(50),
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "spear".into(),
            revision_ref: "definition-r1".into(),
        },
        quantity: 5,
    });
    let read = journal.begin_carried_read(session(A)).expect("free");
    assert!(journal.keep_carried(read, Arc::new(spear)));
    write(Unsaved::Overtake).changed_only(id(50));
    assert!(journal.carried(session(A)).is_none(), "the copy holds it");
}

/// Two readers begin while nothing is known. The slower one found the rows from before the potion
/// that was drunk meanwhile, and may not put them back.
#[tokio::test(start_paused = true)]
async fn a_read_from_before_an_action_is_not_kept() {
    let journal = journal();
    let first = journal
        .begin_carried_read(session(A))
        .expect("nothing is unsaved");
    assert!(journal.keep_carried(first, Arc::new(inventory(0))));
    let slow = journal
        .begin_carried_read(session(A))
        .expect("nothing is unsaved");
    act(&journal, 1, A, &[50]).expect("potion");
    let shown = journal.carried(session(A)).expect("known");
    assert!(!journal.keep_carried(slow, Arc::new(inventory(0))));
    let kept = journal.carried(session(A)).expect("known");
    assert!(Arc::ptr_eq(&shown, &kept), "the potion stays drunk");
}

/// A commit-first action on an item that lies on the floor waits for the player who dropped it.
#[tokio::test(start_paused = true)]
async fn an_action_waits_for_the_items_it_names() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    act(&journal, 1, A, &[50]).expect("drop");
    beside(&journal, &store, &owner, async {
        let ready = journal
            .commit_first_on(&[session(B)], &[id(50)], soon())
            .await;
        assert!(ready.is_ok());
        assert_eq!(store.with(|durable| durable.items.clone()), [id(1)]);
    })
    .await;
}

#[test]
fn a_session_is_found_by_its_name_until_it_is_over() {
    let journal = journal();
    let name = session(1).game_session;
    assert_eq!(journal.session_of(name), None);
    load(&journal, 1);
    assert_eq!(journal.session_of(name), Some(session(1)));
    assert_eq!(act(&journal, 1, 1, &[7]), Ok(()));
    journal.forget_carried(session(1).character);
    assert_eq!(journal.session_of(name), Some(session(1)));
    assert_eq!(journal.session_of(session(2).game_session), None);
}

/// The corpse in the tests. The items `number` and `number` + 1 lie in it.
const CORPSE: u8 = 80;

fn corpse(entries: &[u8]) -> CorpseCopy {
    let lying = (0..)
        .zip(entries)
        .map(|(placement_ordinal, entry)| BackpackEntry {
            placement_ordinal,
            item: InventoryItem {
                item_instance_id: id(*entry),
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "loot".into(),
                    revision_ref: "definition-r1".into(),
                },
                quantity: 1,
            },
        });
    CorpseCopy::for_test(id(CORPSE), id(A), lying.collect())
}

/// Read the corpse as the first player who loots it does. Everybody may loot it.
fn open(journal: &ChannelJournal, entries: &[u8]) {
    let read = journal.begin_corpse_read(id(CORPSE)).expect("free");
    assert!(journal.keep_corpse(read, Arc::new(corpse(entries)), Instant::now()));
}

/// `actor` takes `entry` with action `number`, as planned from the copies `from`.
fn take(
    journal: &ChannelJournal,
    (number, actor, entry): (u8, u8, u8),
    from: (&Arc<ItemUseInventory>, &Arc<CorpseCopy>),
) -> Result<(), NotRecorded> {
    // The corpse is read and not changed, as in the store.
    let loot = item(number, actor, &[entry, CORPSE])
        .changing_only(vec![id(entry)])
        .under_lane(SpellLane::for_scope(scope()));
    let mut left = CorpseCopy::clone(from.1);
    left.entries
        .retain(|lying| lying.item.item_instance_id != id(entry));
    journal.record_loot(loot, from, (inventory(u16::from(number)), left))
}

/// As [`take`] from what memory shows now.
fn take_now(journal: &ChannelJournal, number: u8, actor: u8, entry: u8) -> Result<(), NotRecorded> {
    let carried = journal.carried(session(actor)).expect("loaded");
    let held = journal.corpse(id(CORPSE)).expect("open");
    take(journal, (number, actor, entry), (&carried, &held))
}

fn lies_in_the_corpse(journal: &ChannelJournal) -> Option<Vec<[u8; 16]>> {
    let held = journal.corpse(id(CORPSE))?;
    Some(
        held.entries
            .iter()
            .map(|entry| entry.item.item_instance_id)
            .collect(),
    )
}

/// Two players look into one corpse and both take the sword. One gets it. The other plans again
/// from the copy without it, and his own items are as before.
#[tokio::test(start_paused = true)]
async fn of_two_looters_one_gets_the_item() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    load(&journal, B);
    open(&journal, &[81, 82]);
    let held = journal.corpse(id(CORPSE)).expect("open");
    let [first, second] = [A, B].map(|actor| journal.carried(session(actor)).expect("loaded"));
    assert_eq!(take(&journal, (1, B, 81), (&second, &held)), Ok(()));
    assert_eq!(
        take(&journal, (2, A, 81), (&first, &held)),
        Err(NotRecorded::Differs)
    );
    let unchanged = journal.carried(session(A)).expect("loaded");
    assert!(Arc::ptr_eq(&first, &unchanged));
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(82)]));
    assert_eq!(take_now(&journal, 3, A, 82), Ok(()));
    assert_eq!(lies_in_the_corpse(&journal), Some(Vec::new()));
    beside(&journal, &store, &owner, seconds(6)).await;
    store.with(|durable| {
        assert_eq!(durable.items, [id(1), id(3)]);
        assert_eq!(durable.groups, [2], "one corpse, two items, one save");
    });
}

/// Loot All out of two corpses is one entry. When somebody took from one of them meanwhile, it
/// takes nothing from the other, and when its save is refused both copies go.
#[tokio::test(start_paused = true)]
async fn loot_of_several_corpses_is_recorded_whole_or_not_at_all() {
    const OTHER: u8 = 90;
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(3)));
    load(&journal, A);
    load(&journal, B);
    open(&journal, &[81, 82]);
    let mut other = corpse(&[91]);
    other.corpse = id(OTHER);
    let read = journal.begin_corpse_read(id(OTHER)).expect("free");
    assert!(journal.keep_corpse(read, Arc::new(other), Instant::now()));
    let shown = || [CORPSE, OTHER].map(|corpse| journal.corpse(id(corpse)).expect("open"));
    let take_all = |number: u8, held: [Arc<CorpseCopy>; 2]| {
        let carried = journal.carried(session(A)).expect("loaded");
        let loot =
            item(number, A, &[81, 82, 91, CORPSE, OTHER]).under_lane(SpellLane::for_scope(scope()));
        let corpses = held
            .into_iter()
            .map(|held| {
                let mut left = CorpseCopy::clone(&held);
                left.entries.clear();
                (held, left)
            })
            .collect();
        journal.record_quick_loot(loot, (&carried, inventory(u16::from(number))), corpses)
    };
    let early = shown();
    take_now(&journal, 1, B, 81).expect("from the first corpse");
    let before = journal.carried(session(A)).expect("loaded");
    assert_eq!(take_all(2, early), Err(NotRecorded::Differs));
    let unchanged = journal.carried(session(A)).expect("loaded");
    assert!(Arc::ptr_eq(&before, &unchanged));
    let [_, untouched] = shown();
    assert_eq!(untouched.entries.len(), 1, "nothing left the other corpse");
    assert_eq!(take_all(3, shown()), Ok(()));
    assert!(shown().iter().all(|held| held.entries.is_empty()));
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1)]);
    assert!(journal.corpse(id(CORPSE)).is_none(), "read again");
    assert!(journal.corpse(id(OTHER)).is_none(), "read again");
    assert!(journal.ending(session(A)).is_some());
    assert_eq!(journal.ending(session(B)), None);
}

/// The transaction refuses a loot, for the owner window or the weight. The item is in the corpse
/// again, and what others took from the copy after it goes back too.
#[tokio::test(start_paused = true)]
async fn refused_loot_takes_the_copy_of_the_corpse_with_it() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(1)));
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    open(&journal, &[81, 82]);
    take_now(&journal, 1, A, 81).expect("refused later");
    take_now(&journal, 2, B, 82).expect("from the copy without it");
    act(&journal, 3, C, &[70]).expect("independent");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(3)]);
    assert!(journal.corpse(id(CORPSE)).is_none(), "read again");
    assert!(journal.begin_corpse_read(id(CORPSE)).is_some());
    assert!(journal.ending(session(A)).is_some());
    assert!(journal.ending(session(B)).is_some());
    assert_eq!(journal.ending(session(C)), None);
}

/// A decay, a skinning or a loot outside the list. It may not write over unsaved loot. Then it
/// drops the copy, and nobody reads the corpse before it is done.
#[tokio::test(start_paused = true)]
async fn a_writer_of_a_corpse_waits_for_its_loot_and_drops_the_copy() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    open(&journal, &[81, 82]);
    take_now(&journal, 1, A, 81).expect("loot");
    let by_corpse = [id(CORPSE)];
    let by_item = [id(82)];
    assert!(journal.write_corpses(Corpses::These(&by_corpse)).is_none());
    assert!(
        journal.may_loot(),
        "only a writer of all corpses stops loot"
    );
    let other = [id(90)];
    drop(
        journal
            .write_corpses(Corpses::These(&other))
            .expect("another corpse"),
    );
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(82)]));

    beside(&journal, &store, &owner, async {
        let deadline = soon();
        assert!(
            journal
                .loot_saved(Corpses::These(&by_corpse), deadline)
                .await
        );
        assert!(Instant::now() < deadline, "the save came early");
    })
    .await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1)]);

    // The writer knows only an item that lies in it.
    let writer = journal
        .write_corpses(Corpses::These(&by_item))
        .expect("all is saved");
    assert!(journal.corpse(id(CORPSE)).is_none());
    assert!(journal.begin_corpse_read(id(CORPSE)).is_none());
    drop(writer);

    // A read that began before a writer may have found the rows as they were.
    let slow = journal.begin_corpse_read(id(CORPSE)).expect("free");
    drop(
        journal
            .write_corpses(Corpses::These(&by_corpse))
            .expect("free"),
    );
    assert!(!journal.keep_corpse(slow, Arc::new(corpse(&[82])), Instant::now()));
    assert!(journal.corpse(id(CORPSE)).is_none());
}

/// The sweep of the server save finds the corpses itself. Players who go on looting may not keep
/// it out for ever.
#[tokio::test(start_paused = true)]
async fn a_writer_of_all_corpses_stops_new_loot_for_a_moment() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    open(&journal, &[81, 82]);
    act(&journal, 1, A, &[50]).expect("a potion is no loot");
    drop(
        journal
            .write_corpses(Corpses::Any)
            .expect("no loot is unsaved"),
    );
    assert!(journal.corpse(id(CORPSE)).is_none(), "all copies go");
    assert!(journal.may_loot());

    open(&journal, &[81, 82]);
    take_now(&journal, 2, A, 81).expect("loot");
    assert!(journal.write_corpses(Corpses::Any).is_none());
    assert!(!journal.may_loot());
    beside(&journal, &store, &owner, async {
        assert!(journal.loot_saved(Corpses::Any, soon()).await);
        assert!(journal.write_corpses(Corpses::Any).is_some());
        seconds(1).await;
    })
    .await;
    assert!(journal.may_loot());
}

/// A click on one body goes to the store. What others loot from the bodies beside it is not saved
/// yet: the click waits for none of it, and stops nobody.
#[tokio::test(start_paused = true)]
async fn a_writer_of_one_corpse_waits_for_no_loot_from_another() {
    let journal = journal();
    load(&journal, A);
    open(&journal, &[81, 82]);
    take_now(&journal, 1, A, 81).expect("loot");
    assert!(
        journal
            .write_corpses(Corpses::These(&[id(CORPSE)]))
            .is_none()
    );
    let clicked = [id(90)];
    assert!(
        journal
            .loot_saved(Corpses::These(&clicked), Instant::now())
            .await
    );
    assert!(journal.write_corpses(Corpses::These(&clicked)).is_some());
    assert!(journal.may_loot());
    assert!(journal.corpse(id(CORPSE)).is_some(), "its copy stays");
}

/// The most that a player may carry is read once. It holds for his next actions, and is read again
/// when his items are.
#[tokio::test(start_paused = true)]
async fn the_limit_of_a_player_lives_as_long_as_the_copy() {
    let journal = journal();
    load(&journal, A);
    assert!(journal.carried_with_limit(session(A)).is_none());
    let read = journal.begin_carried_read(session(A)).expect("free");
    assert!(journal.keep_carried_up_to(read, Arc::new(inventory(0)), Some(400)));
    act(&journal, 1, A, &[50]).expect("potion");
    let (shown, limit) = journal.carried_with_limit(session(A)).expect("known");
    assert_eq!((shown.keys[0].1, limit), (1, 400));
    journal.forget_carried(session(A).character);
    assert!(journal.carried_with_limit(session(A)).is_none());
}

/// Only the player who did the most damage may loot at first.
#[tokio::test(start_paused = true)]
async fn a_corpse_becomes_free_when_the_time_of_its_owner_ends() {
    let journal = journal();
    let read = journal.begin_corpse_read(id(CORPSE)).expect("free");
    let free = Instant::now() + Duration::from_secs(10);
    assert!(journal.keep_corpse(read, Arc::new(corpse(&[81])), free));
    assert!(!journal.corpse_is_free(id(CORPSE)));
    seconds(10).await;
    assert!(journal.corpse_is_free(id(CORPSE)));
    assert!(!journal.corpse_is_free(id(90)), "unknown");
}

/// `actor` drops item `seed` on the cell `cell` with action `number`.
fn drop_on(journal: &ChannelJournal, (number, actor, seed): (u8, u8, u8), cell: u8) {
    let lying = LoopGroundItem {
        native_corpse: false,
        player_corpse: false,
        source_native_ground: false,
        source_plain_corpse: false,
        field_collision: None,
        stack_ordinal: 0,
        item: GroundItemInstance {
            item_instance_id: id(seed),
            world_id: scope().world_id(),
            runtime_scope: scope(),
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: "stone".into(),
                revision_ref: "r".into(),
            },
            quantity: 1,
            runtime_scope_ownership_generation: generation().get(),
            ground: GroundPlacement {
                spatial_position: vec![cell],
                corpse_ref: Vec::new(),
                map_revision: "m".into(),
                content_revision: "c".into(),
                native_room_placement_context: Vec::new(),
            },
            minted_transaction_id: id(number),
        },
    };
    let from = journal.carried(session(actor)).expect("loaded");
    let dropped = item(number, actor, &[seed])
        .dropping(lying)
        .under_lane(SpellLane::for_scope(scope()));
    journal
        .record_item(dropped, &from, inventory(u16::from(number)))
        .expect("drop");
}

fn lies_on_the_ground(journal: &ChannelJournal) -> Vec<[u8; 16]> {
    journal
        .unsaved_drops()
        .iter()
        .map(|drop| drop.item.item_instance_id)
        .collect()
}

/// Everybody sees a drop from the moment it was made. A command waits for the drops near its
/// player only. No drop is loot, so the sweep of the corpses does not wait for one.
#[tokio::test(start_paused = true)]
async fn a_drop_is_shown_until_it_is_saved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    load(&journal, B);
    drop_on(&journal, (1, A, 60), 1);
    drop_on(&journal, (2, B, 61), 2);
    assert_eq!(lies_on_the_ground(&journal), [id(60), id(61)]);
    assert!(journal.write_corpses(Corpses::Any).is_some());
    assert!(journal.may_loot());
    assert!(
        journal
            .drops_saved(|cell| cell == [3], Instant::now())
            .await,
        "nothing lies there"
    );
    assert!(
        !journal
            .drops_saved(|cell| cell == [2], Instant::now())
            .await,
        "not saved yet"
    );
    beside(&journal, &store, &owner, async {
        let deadline = soon();
        assert!(journal.drops_saved(|cell| cell == [2], deadline).await);
        assert!(Instant::now() < deadline, "the save came early");
    })
    .await;
    assert!(lies_on_the_ground(&journal).is_empty());
    assert_eq!(journal.drops_lost(), 0);
    store.with(|durable| {
        assert_eq!(durable.items, [id(1), id(2)]);
        assert_eq!(durable.groups, [2], "the lane is held once");
    });
}

/// `actor` picks up the unsaved drop `seed` with action `number`.
fn pick_up_on(
    journal: &ChannelJournal,
    (number, actor, seed): (u8, u8, u8),
) -> Result<(), NotRecorded> {
    let drop = journal
        .unsaved_drops()
        .into_iter()
        .find(|drop| drop.item.item_instance_id == id(seed))
        .expect("it lies there");
    lift(journal, (number, actor, seed), drop)
}

fn lift(
    journal: &ChannelJournal,
    (number, actor, seed): (u8, u8, u8),
    drop: Arc<LoopGroundItem>,
) -> Result<(), NotRecorded> {
    let from = journal.carried(session(actor)).expect("loaded");
    let lifted = item(number, actor, &[seed])
        .lifting(drop)
        .under_lane(SpellLane::for_scope(scope()));
    journal.record_item(lifted, &from, inventory(u16::from(number)))
}

/// B takes what A dropped, before either is saved. From then on nobody sees it, also not when
/// only the drop is saved and the stored Ground has the item. The two are saved in order.
#[tokio::test(start_paused = true)]
async fn a_drop_that_is_picked_up_is_shown_to_nobody() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    load(&journal, B);
    drop_on(&journal, (1, A, 60), 1);
    let seen = journal.unsaved_drops().pop().expect("the drop");
    pick_up_on(&journal, (2, B, 60)).expect("pickup");
    assert!(lies_on_the_ground(&journal).is_empty());
    assert_eq!(journal.unsaved_pickups(), [id(60)].into());
    assert_eq!(
        lift(&journal, (3, A, 60), Arc::clone(&seen)),
        Err(NotRecorded::Differs),
        "one item is picked up once"
    );
    // Dropped again it lies there again.
    drop_on(&journal, (4, B, 60), 2);
    assert_eq!(lies_on_the_ground(&journal), [id(60)]);
    assert!(journal.unsaved_pickups().is_empty());
    pick_up_on(&journal, (5, A, 60)).expect("pickup");
    assert!(
        !journal
            .drops_saved(|cell| cell == [2], Instant::now())
            .await,
        "a command near the cell waits for a pickup too"
    );
    assert!(journal.write_corpses(Corpses::Any).is_some(), "no loot");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert!(journal.unsaved_pickups().is_empty());
    assert_eq!(journal.drops_lost(), 0);
    store.with(|durable| {
        assert_eq!(durable.items, [id(1), id(2), id(4), id(5)]);
        assert_eq!(durable.groups, [1; 4], "one item moves once in a save");
    });
    // The drop is saved, so the item belongs to the stored Ground and its writers.
    assert_eq!(lift(&journal, (6, B, 60), seen), Err(NotRecorded::Differs));
}

/// The drop of A is refused for good, so B never had the item. Whoever shows the Ground is told.
#[tokio::test(start_paused = true)]
async fn a_refused_drop_takes_its_pickup_with_it() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(1)));
    load(&journal, A);
    load(&journal, B);
    drop_on(&journal, (1, A, 60), 1);
    pick_up_on(&journal, (2, B, 60)).expect("pickup");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert!(store.with(|durable| durable.items.is_empty()));
    assert_eq!(journal.drops_lost(), 2);
    assert!(journal.unsaved_pickups().is_empty());
    assert!(journal.ending(session(A)).is_some());
    assert!(journal.ending(session(B)).is_some());
}

/// The transaction refuses a drop. The item is not on the Ground any more, and a picture that
/// shows it is told so. The drop of another player stays.
#[tokio::test(start_paused = true)]
async fn a_refused_drop_goes_from_the_ground() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(1)));
    load(&journal, A);
    load(&journal, B);
    drop_on(&journal, (1, A, 60), 1);
    drop_on(&journal, (2, A, 61), 1);
    drop_on(&journal, (3, B, 62), 1);
    beside(&journal, &store, &owner, seconds(6)).await;
    assert!(lies_on_the_ground(&journal).is_empty());
    assert_eq!(journal.drops_lost(), 2);
    assert_eq!(store.with(|durable| durable.items.clone()), [id(3)]);
    assert!(journal.ending(session(A)).is_some());
    assert_eq!(journal.ending(session(B)), None);
}

/// The Ground cell of [`slay`].
const CELL: [u8; 1] = [5];

/// The MINT of the corpse `body`, of a monster that `actor` killed with action `number`. `entries`
/// lie in it.
fn killed((number, actor): (u8, u8), body: u8, entries: &[u8]) -> QueuedItem {
    let touches: Vec<_> = std::iter::once(body)
        .chain(entries.iter().copied())
        .collect();
    let mut copy = corpse(entries);
    copy.corpse = id(body);
    item(number, actor, &touches)
        .under_lane(SpellLane::for_scope(scope()))
        .beside_the_carried()
        .with_corpse(NewCorpse {
            copy: Arc::new(copy),
            cell: CELL.to_vec(),
        })
}

/// `actor` kills a monster with action `number`. `entries` lie in its corpse.
fn slay(journal: &ChannelJournal, kill: (u8, u8), entries: &[u8]) -> Result<(), NotRecorded> {
    journal.record_kill_corpse(killed(kill, CORPSE, entries))
}

fn looks_like(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "r".into(),
    }
}

/// The body changes after ten seconds and is gone after a minute.
fn stages() -> Arc<[CorpseStage]> {
    [("fresh", 10), ("old", 60)]
        .map(|(key, ends)| CorpseStage {
            definition: looks_like(key),
            ends: Duration::from_secs(ends),
        })
        .into()
}

/// As [`slay`] for a body that lies in memory alone, beside `stored` corpses in the store.
fn leave_lying(
    journal: &ChannelJournal,
    kill: (u8, u8),
    (body, entries): (u8, &[u8]),
    stored: usize,
) -> Result<(), NotRecorded> {
    journal.hold_kill_corpse(killed(kill, body, entries), stages(), stored)
}

fn lies_in_memory(journal: &ChannelJournal) -> bool {
    journal.held_corpses().len() == 1 && journal.unsaved_corpses().is_empty()
}

/// Nobody touches the body. It looks older, opens to everybody after ten seconds, and is gone
/// after its minute. The store never heard of it, also not when everything else was saved.
#[tokio::test(start_paused = true)]
async fn a_body_that_nobody_touches_is_never_saved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    assert!(lies_in_memory(&journal));
    assert_eq!(journal.corpses_in_memory(), [id(CORPSE)]);
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(81)]));
    assert!(!journal.corpse_is_free(id(CORPSE)));
    assert!(journal.begin_corpse_read(id(CORPSE)).is_none(), "no row");
    assert_eq!(journal.age_held_corpses(), AgedCorpses::default());
    act(&journal, 2, A, &[70]).expect("a potion");
    beside(&journal, &store, &owner, seconds(10)).await;
    assert!(journal.corpse_is_free(id(CORPSE)), "from its death on");
    assert_eq!(
        journal.age_held_corpses(),
        AgedCorpses {
            gone: Vec::new(),
            changed: vec![(id(CORPSE), looks_like("old"))],
        }
    );
    assert_eq!(journal.age_held_corpses(), AgedCorpses::default(), "once");
    seconds(50).await;
    assert_eq!(
        take_now(&journal, 3, A, 81),
        Err(NotRecorded::Differs),
        "its time is over"
    );
    assert_eq!(journal.age_held_corpses().gone, [id(CORPSE)]);
    assert!(journal.corpses_in_memory().is_empty());
    assert!(journal.corpse(id(CORPSE)).is_none());
    assert_eq!(store.with(|durable| durable.items.clone()), [id(2)]);
    assert_eq!(journal.drops_lost(), 0);
}

/// Two players take from one body that only memory knows. The first take saves the whole corpse
/// before it, and the second one finds the same entry. Everything is saved once and in order.
#[tokio::test(start_paused = true)]
async fn the_first_take_saves_the_corpse_before_what_is_taken() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    load(&journal, B);
    leave_lying(&journal, (1, A), (CORPSE, &[81, 82]), 0).expect("a kill");
    beside(&journal, &store, &owner, seconds(12)).await;
    assert!(store.with(|durable| durable.items.is_empty()));
    take_now(&journal, 2, B, 81).expect("free loot");
    assert!(!lies_in_memory(&journal));
    assert_eq!(journal.unsaved_corpses().len(), 1);
    assert!(journal.corpse_is_free(id(CORPSE)), "it stays free");
    take_now(&journal, 3, A, 82).expect("the rest");
    assert_eq!(lies_in_the_corpse(&journal), Some(Vec::new()));
    beside(&journal, &store, &owner, seconds(6)).await;
    store.with(|durable| {
        assert_eq!(durable.items, [id(1), id(2), id(3)]);
        assert_eq!(durable.groups.first(), Some(&1), "the MINT stands alone");
    });
    assert!(journal.corpse_is_free(id(CORPSE)), "also after the save");
    assert_eq!(journal.age_held_corpses(), AgedCorpses::default());
    assert!(owner.dropped().is_empty());
}

/// Whatever names the corpse or something in it, as a bag that is opened or an item that is thrown
/// into it, finds its rows first. A writer of all corpses works on rows, and leaves it alone.
#[tokio::test(start_paused = true)]
async fn a_writer_waits_until_the_body_it_names_is_saved() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    drop(journal.write_corpses(Corpses::Any).expect("no rows"));
    let other = [id(90)];
    drop(
        journal
            .write_corpses(Corpses::These(&other))
            .expect("other"),
    );
    assert!(journal.loot_saved(Corpses::Any, Instant::now()).await);
    assert!(
        journal
            .drops_saved(|cell| cell == CELL, Instant::now())
            .await
    );
    assert!(lies_in_memory(&journal), "nobody touched it");
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(81)]));

    let inside = [id(81)];
    assert!(journal.write_corpses(Corpses::These(&inside)).is_none());
    assert_eq!(journal.unsaved_corpses().len(), 1);
    beside(&journal, &store, &owner, async {
        let deadline = soon();
        assert!(journal.loot_saved(Corpses::These(&inside), deadline).await);
        assert!(Instant::now() < deadline, "the save came early");
    })
    .await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1)]);
    assert!(journal.write_corpses(Corpses::These(&inside)).is_some());
}

/// Animate Dead finds its corpse by the cell.
#[tokio::test(start_paused = true)]
async fn a_body_is_found_by_its_cell() {
    let journal = journal();
    load(&journal, A);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    assert!(!journal.store_corpses_on(&[6]));
    assert!(lies_in_memory(&journal));
    assert!(journal.store_corpses_on(&CELL));
    assert!(!lies_in_memory(&journal));
    assert!(!journal.store_corpses_on(&CELL));
}

/// The killer leaves and his bodies lie on. One with loot is saved before his session ends, and
/// another player loots it. An empty one stays in memory until its time is over.
#[tokio::test(start_paused = true)]
async fn a_body_outlives_the_session_of_its_killer() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    load(&journal, B);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    leave_lying(&journal, (2, A), (91, &[92]), 0).expect("a kill");
    leave_lying(&journal, (4, A), (93, &[]), 0).expect("a kill");
    take_now(&journal, 3, A, 81).expect("loot");
    assert!(!journal.is_left_behind(id(93)));
    beside(&journal, &store, &owner, async {
        journal
            .leave(session(A), Instant::now() + Duration::from_secs(20))
            .await
            .expect("saved")
            .released(session(A));
    })
    .await;
    assert_eq!(
        store.with(|durable| durable.items.clone()),
        [id(1), id(3), id(2)],
        "everything once, and nothing of the empty body"
    );
    assert_eq!(journal.age_held_corpses(), AgedCorpses::default());
    assert_eq!(journal.corpses_in_memory(), [id(93)]);
    assert!(journal.is_left_behind(id(93)) && !journal.is_left_behind(id(91)));
    assert!(
        !journal.loot_saved(Corpses::These(&[id(93)]), soon()).await,
        "nothing can be put into it"
    );
    beside(&journal, &store, &owner, seconds(11)).await;
    assert!(journal.corpse_is_free(id(91)), "from its death on");
    let lying = journal.corpse(id(91)).expect("it lies there");
    let carried = journal.carried(session(B)).expect("loaded");
    let loot = item(5, B, &[92, 91])
        .changing_only(vec![id(92)])
        .under_lane(SpellLane::for_scope(scope()));
    let mut left = CorpseCopy::clone(&lying);
    left.entries.clear();
    journal
        .record_loot(loot, (&carried, &lying), (inventory(5), left))
        .expect("the loot of somebody else");
    beside(&journal, &store, &owner, seconds(50)).await;
    assert_eq!(
        store.with(|durable| durable.items.clone()),
        [id(1), id(3), id(2), id(5)]
    );
    assert_eq!(journal.age_held_corpses().gone, [id(93)]);
    assert!(owner.dropped().is_empty());
}

/// A planned stop saves the bodies that still hold loot.
#[tokio::test(start_paused = true)]
async fn a_planned_stop_saves_the_loot_that_lies_there() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    leave_lying(&journal, (2, A), (91, &[]), 0).expect("a kill");
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    shutdown.cancel();
    let end = journal.run(&store, &owner, &sequencer, &shutdown).await;
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1)]);
}

/// The store has a place for one body only. The stop saves the newer one and says that it left the
/// other, because the end of the list alone looks like a stop that lost nothing.
#[tokio::test(start_paused = true)]
async fn a_planned_stop_says_how_many_bodies_it_left() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    seconds(1).await;
    leave_lying(&journal, (2, A), (91, &[92]), 0).expect("a kill");
    let stored = crate::durability::item_decay_retire::COMBAT01_CORPSES_PER_SCOPE - 513;
    leave_lying(&journal, (3, A), (93, &[]), stored).expect("an empty body is no loss");
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    shutdown.cancel();
    let end = journal.run(&store, &owner, &sequencer, &shutdown).await;
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(store.with(|durable| durable.items.clone()), [id(2)]);
    owner.with(|reports| assert!(reports.contains(&SaveReport::BodiesLeft { bodies: 1 })));
}

/// The store refuses the corpse for good. Who took from it loses that. A body that nobody touched
/// stays, unless its killer is gone.
#[tokio::test(start_paused = true)]
async fn a_refused_corpse_leaves_the_other_bodies() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(1)));
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    leave_lying(&journal, (2, A), (91, &[92]), 0).expect("a kill");
    leave_lying(&journal, (3, C), (93, &[94]), 0).expect("a kill");
    take_now(&journal, 4, B, 81).expect("loot");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert!(store.with(|durable| durable.items.is_empty()));
    assert!(journal.ending(session(A)).is_some());
    assert!(journal.ending(session(B)).is_some());
    assert_eq!(journal.ending(session(C)), None);
    assert_eq!(journal.corpses_in_memory(), [id(93)]);
    assert!(journal.corpse(id(93)).is_some(), "its only copy");
}

/// The answer to the COMMIT of a corpse that was touched is lost. It is not made again.
#[tokio::test(start_paused = true)]
async fn a_touched_body_with_an_unknown_commit_is_made_once() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.faults.extend([Fault::LostAfter, Fault::LostBefore]));
    load(&journal, A);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), 0).expect("a kill");
    take_now(&journal, 2, A, 81).expect("loot");
    beside(&journal, &store, &owner, seconds(15)).await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1), id(2)]);
    assert!(owner.dropped().is_empty());
}

/// A take that finds no place for its corpse in the scope changes nothing. When the store has a
/// place again, the same take goes through. A killer that stands still is waited for as well.
#[tokio::test(start_paused = true)]
async fn a_take_without_a_place_for_its_corpse_changes_nothing() {
    let journal = journal();
    load(&journal, A);
    load(&journal, B);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), MOST_STORED_CORPSES).expect("memory has room");
    assert_eq!(take_now(&journal, 2, B, 81), Err(NotRecorded::Full));
    assert!(lies_in_memory(&journal));
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(81)]));
    assert!(!journal.owes_items(session(B).game_session));
    let inside = [id(81)];
    assert!(!journal.loot_saved(Corpses::These(&inside), soon()).await);
    journal.stored_corpses(MOST_STORED_CORPSES - 1);
    let busy = journal
        .commit_first(&[session(A)], soon())
        .await
        .expect("nothing is unsaved");
    assert_eq!(take_now(&journal, 3, B, 81), Err(NotRecorded::Frozen));
    assert!(lies_in_memory(&journal));
    drop(busy);
    take_now(&journal, 4, B, 81).expect("a place");
    assert_eq!(journal.unsaved_corpses().len(), 1);
}

/// The store holds as many corpses as takes may fill. The bodies of a killer who leaves still get a
/// place: nobody could loot them otherwise.
#[tokio::test(start_paused = true)]
async fn the_bodies_of_a_leaving_killer_are_stored_beside_a_full_store() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    load(&journal, B);
    leave_lying(&journal, (1, A), (CORPSE, &[81]), MOST_STORED_CORPSES).expect("memory has room");
    assert_eq!(take_now(&journal, 2, B, 81), Err(NotRecorded::Full));
    beside(&journal, &store, &owner, async {
        journal
            .leave(session(A), Instant::now() + Duration::from_secs(20))
            .await
            .expect("saved")
            .released(session(A));
    })
    .await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1)]);
    assert!(!lies_in_memory(&journal));
}

/// Body `number`, on a cell of its own for every four of them, with one item in it.
fn lying(number: u16) -> ([u8; 16], [u8; 16], Vec<u8>, QueuedItem) {
    let bytes = number.to_be_bytes();
    let numbered = |kind: u8| {
        let mut id = id(kind);
        (id[13], id[14]) = (bytes[0], bytes[1]);
        id
    };
    let (body, inside) = (numbered(CORPSE), numbered(81));
    let cell = (number / 4).to_be_bytes().to_vec();
    let mut killed = killed((1, A), CORPSE, &[81]);
    killed.id = numbered(1);
    killed.touches = vec![body, inside];
    killed.keys = killed.touches.clone();
    let mut copy = corpse(&[81]);
    copy.corpse = body;
    for entry in &mut copy.entries {
        entry.item.item_instance_id = inside;
    }
    killed.corpse = Some(Arc::new(NewCorpse {
        copy: Arc::new(copy),
        cell: cell.clone(),
    }));
    (body, inside, cell, killed)
}

/// Ten thousand bodies lie in memory. A kill, a touch and a tick look only at the bodies that they
/// are about.
#[tokio::test(start_paused = true)]
async fn what_is_done_with_one_body_does_not_look_at_the_others() {
    let journal = journal();
    load(&journal, A);
    let visited = || journal.lock().expect("on").take_visited();
    for number in 0..10_000 {
        let (.., killed) = lying(number);
        journal
            .hold_kill_corpse(killed, stages(), 0)
            .expect("a kill");
    }
    assert_eq!(journal.corpses_in_memory().len(), 10_000);
    visited();

    assert_eq!(journal.age_held_corpses(), AgedCorpses::default());
    assert_eq!(visited(), 0, "no stage is over");
    seconds(5).await;
    let (_, _, cell, killed) = lying(10_000);
    assert_eq!(journal.held_on_cell(&cell), 0);
    journal
        .hold_kill_corpse(killed, stages(), 0)
        .expect("a kill");
    assert_eq!(journal.held_on_cell(&cell), 1);
    assert!(visited() <= 2, "a kill");

    let (body, inside, ..) = lying(7);
    assert!(
        !journal
            .loot_saved(Corpses::These(&[inside]), Instant::now())
            .await
    );
    assert_eq!(journal.unsaved_corpses().len(), 1);
    assert!(visited() <= 4, "a touch");
    let (_, _, cell, _) = lying(8);
    assert!(journal.store_corpses_on(&cell));
    assert_eq!(journal.unsaved_corpses().len(), 5);
    assert!(visited() <= 20, "the four bodies of a cell");
    assert!(journal.corpse(body).is_some());

    seconds(5).await;
    assert_eq!(journal.age_held_corpses().changed.len(), 9_995);
    visited();
    seconds(5).await;
    assert_eq!(journal.age_held_corpses().changed.len(), 1);
    assert!(visited() <= 2, "one body is due");
}

/// Memory keeps so many bodies and no more. Then a new one is left to the store, and no body that
/// players see goes for it.
#[tokio::test(start_paused = true)]
async fn a_full_memory_forgets_no_body() {
    let journal = journal();
    load(&journal, A);
    for number in 0..32_768 {
        let (.., killed) = lying(number);
        journal
            .hold_kill_corpse(killed, stages(), 0)
            .expect("a kill");
    }
    let (.., killed) = lying(32_768);
    assert_eq!(
        journal.hold_kill_corpse(killed, stages(), 0),
        Err(NotRecorded::Full)
    );
    assert_eq!(journal.corpses_in_memory().len(), 32_768);
    assert!(journal.corpse(lying(0).0).is_some());
}

/// The killer loots the corpse at once. The others wait, and their time runs from the save, as the
/// store counts it. The loot is saved behind the corpse that it came from.
#[tokio::test(start_paused = true)]
async fn the_corpse_of_a_kill_is_looted_before_its_save() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    slay(&journal, (1, A), &[81, 82]).expect("a kill");
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(81), id(82)]));
    assert_eq!(journal.unsaved_corpses().len(), 1);
    take_now(&journal, 2, A, 81).expect("loot");
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(82)]));
    seconds(11).await;
    assert!(!journal.corpse_is_free(id(CORPSE)), "it is not saved");
    assert_eq!(journal.drops_lost(), 0);
    beside(&journal, &store, &owner, seconds(6)).await;
    store.with(|durable| {
        assert_eq!(durable.items, [id(1), id(2)]);
        assert_eq!(
            durable.groups,
            [1, 1],
            "the MINT proves what the loot takes"
        );
    });
    assert!(journal.unsaved_corpses().is_empty());
    assert_eq!(lies_in_the_corpse(&journal), Some(vec![id(82)]));
    assert_eq!(journal.drops_lost(), 1, "the stored Ground has it now");
    assert!(!journal.corpse_is_free(id(CORPSE)));
    seconds(10).await;
    assert!(journal.corpse_is_free(id(CORPSE)));
}

/// The save of a corpse is refused for good. Whoever took from it loses that too, and nobody else
/// loses anything.
#[tokio::test(start_paused = true)]
async fn a_refused_corpse_takes_only_the_loot_out_of_it() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.bad_item = Some(id(1)));
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    slay(&journal, (1, A), &[81, 82]).expect("refused later");
    take_now(&journal, 2, B, 82).expect("shared loot");
    act(&journal, 3, C, &[70]).expect("independent");
    beside(&journal, &store, &owner, seconds(6)).await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(3)]);
    assert!(journal.unsaved_corpses().is_empty());
    assert!(journal.corpse(id(CORPSE)).is_none(), "it never was");
    assert!(journal.ending(session(A)).is_some());
    assert!(journal.ending(session(B)).is_some());
    assert_eq!(journal.ending(session(C)), None);
}

/// The answer to the COMMIT of the corpse is lost. It is found by its id and not made again, and
/// the loot goes on behind it. The session of the killer ends only when both are saved.
#[tokio::test(start_paused = true)]
async fn a_corpse_with_an_unknown_commit_is_made_once() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| {
        durable
            .faults
            .extend([Fault::LostAfter, Fault::LostBefore, Fault::LostAfter]);
    });
    load(&journal, A);
    slay(&journal, (1, A), &[81]).expect("a kill");
    take_now(&journal, 2, A, 81).expect("loot");
    beside(&journal, &store, &owner, async {
        journal
            .leave(session(A), Instant::now() + Duration::from_secs(20))
            .await
            .expect("saved")
            .released(session(A));
    })
    .await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(1), id(2)]);
    assert!(owner.dropped().is_empty());
    assert_eq!(slay(&journal, (3, A), &[82]), Err(NotRecorded::Ended));
}

/// A decay pass or a sweep works on the stored corpses. It waits for an unsaved one, and no corpse
/// is made in memory while it works.
#[tokio::test(start_paused = true)]
async fn a_corpse_of_a_kill_and_a_writer_of_corpses_wait_for_each_other() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    let other = [id(90)];
    let writer = journal
        .write_corpses(Corpses::These(&other))
        .expect("nothing is unsaved");
    assert_eq!(slay(&journal, (1, A), &[81]), Err(NotRecorded::Differs));
    assert!(journal.corpse(id(CORPSE)).is_none());
    drop(writer);

    slay(&journal, (2, A), &[81]).expect("a kill");
    assert!(journal.begin_corpse_read(id(CORPSE)).is_none());
    let made = [id(CORPSE)];
    assert!(journal.write_corpses(Corpses::These(&made)).is_none());
    assert!(journal.write_corpses(Corpses::Any).is_none());
    assert_eq!(
        slay(&journal, (3, B), &[82]),
        Err(NotRecorded::Differs),
        "the sweep gets its turn"
    );
    let near = |cell: &[u8]| cell == CELL;
    assert!(!journal.drops_saved(near, Instant::now()).await);
    assert!(
        journal
            .drops_saved(|cell| cell == [6], Instant::now())
            .await
    );
    beside(&journal, &store, &owner, async {
        let deadline = soon();
        assert!(journal.drops_saved(near, deadline).await);
        assert!(journal.loot_saved(Corpses::Any, deadline).await);
        assert!(Instant::now() < deadline, "the save came early");
    })
    .await;
    assert_eq!(store.with(|durable| durable.items.clone()), [id(2)]);
    assert!(journal.write_corpses(Corpses::Any).is_some());
}

/// The next save of `stream`, of everything that waits now.
fn cut(journal: &ChannelJournal, stream: u8) -> Option<ChannelSave> {
    let mut list = journal.lock().expect("on");
    list.begin_round();
    list.cut(stream, true, &mut new_id)
}

/// The item actions of the next save of `stream`.
fn cut_items(journal: &ChannelJournal, stream: u8) -> Option<Vec<[u8; 16]>> {
    cut(journal, stream).map(|save| save.items.iter().map(|item| item.id).collect())
}

fn settle(journal: &ChannelJournal, stream: u8, outcome: SaveOutcome) {
    let mut list = journal.lock().expect("on");
    list.settle(stream, outcome, Instant::now());
}

fn saved(items: usize) -> SaveOutcome {
    SaveOutcome::Saved(SavedBatch {
        items,
        ..SavedBatch::default()
    })
}

/// An action on two items waits for the saves of both, and what follows it waits behind it,
/// although nothing on its way has the third item.
#[tokio::test(start_paused = true)]
async fn an_entry_waits_for_every_save_that_shares_an_owner() {
    let journal = journal();
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    drop_on(&journal, (1, A, 60), 1);
    act(&journal, 2, B, &[50]).expect("potion");
    act(&journal, 3, C, &[60, 50]).expect("on both");
    act(&journal, 4, C, &[71]).expect("of the same Character");
    act(&journal, 5, B, &[72]).expect("potion");
    assert_eq!(cut_items(&journal, 0), Some([1].map(id).to_vec()));
    assert_eq!(cut_items(&journal, 1), Some([2, 5].map(id).to_vec()));
    assert_eq!(cut_items(&journal, 2), None);
    settle(&journal, 0, saved(1));
    assert_eq!(cut_items(&journal, 0), None, "one of the two is on its way");
    settle(&journal, 1, saved(2));
    assert_eq!(cut_items(&journal, 0), Some([3, 4].map(id).to_vec()));
}

/// Item actions with values take a save number, also when the store ends the save behind them. The
/// next save has the number after it, or the store takes it for the save of another owner. Each
/// action is saved with the HP that it alone left, also when the save ends between them.
#[tokio::test(start_paused = true)]
async fn a_shorter_save_of_item_actions_with_values_keeps_its_number() {
    let journal = journal();
    load(&journal, A);
    for number in [1, 2] {
        heal(&journal, number, A, &[50 + number]);
        journal
            .record_position(
                session(A),
                position(u64::from(number), 100 * i32::from(number)),
            )
            .expect("the HP after this one");
    }
    let number = |save: &ChannelSave| save.batch.as_ref().map(|batch| batch.number);
    let first = cut(&journal, 0).expect("both actions");
    assert_eq!((first.items.len(), number(&first)), (2, Some(1)));
    let shorter = first.up_to(1).expect("the first action alone");
    assert_eq!((shorter.items.len(), number(&shorter)), (1, Some(1)));
    assert_eq!(places(&first), [200], "both with the HP after both");
    assert_eq!(places(&shorter), [100], "the first with its own HP");
    settle(&journal, 0, saved(1));
    let second = cut(&journal, 0).expect("the second action");
    assert_eq!((second.items.len(), number(&second)), (1, Some(2)));
    assert_eq!(places(&second), [200]);
}

/// One look cannot tell what the first of two potions did alone. The second one waits for the look
/// of the first, or a save that ends between them would have the healing of both and the items of
/// one.
#[tokio::test(start_paused = true)]
async fn a_second_potion_waits_for_the_healing_of_the_first() {
    let journal = journal();
    load(&journal, A);
    heal(&journal, 1, A, &[51]);
    let from = journal
        .carried(session(A))
        .expect("the carried items are known");
    let second = || item(2, A, &[52]).with_values();
    assert_eq!(
        journal.record_item(second(), &from, inventory(2)),
        Err(NotRecorded::Held)
    );
    // What changes no HP goes on.
    act(&journal, 3, A, &[53]).expect("an action without values");
    journal
        .record_position(session(A), position(1, 100))
        .expect("the HP after the first");
    heal(&journal, 2, A, &[52]);
    journal
        .record_position(session(A), position(2, 200))
        .expect("the HP after the second");
    let all = cut(&journal, 0).expect("all three");
    assert_eq!((all.items.len(), places(&all)), (3, vec![200]));
    let shorter = all.up_to(1).expect("the first action alone");
    assert_eq!((shorter.items.len(), places(&shorter)), (1, vec![100]));
}

/// The look at everybody read the HP, then a potion healed and brought its own HP, and only then
/// the look records. Its older HP must not come after the potion.
#[tokio::test(start_paused = true)]
async fn an_older_look_never_takes_back_a_healing() {
    let journal = journal();
    load(&journal, A);
    let mut old = conditions();
    let read = Instant::now();
    seconds(1).await;
    heal(&journal, 1, A, &[50]);
    let now = Instant::now();
    assert_eq!(
        journal.record_conditions(session(A), conditions()),
        Ok(true)
    );
    assert_eq!(
        journal.record_position_since(session(A), position(2, 100), read, now),
        Ok(true)
    );
    assert_eq!(
        journal.record_position_since(session(A), position(1, 40), read, read),
        Ok(false),
        "the HP from before the potion"
    );
    old.taken_at = old
        .taken_at
        .checked_sub(Duration::from_secs(1))
        .expect("before");
    assert_eq!(journal.record_conditions(session(A), old), Ok(false));
    let save = cut(&journal, 0).expect("the potion");
    assert_eq!((save.items.len(), places(&save)), (1, vec![100]));
    settle(&journal, 0, saved(1));
    assert_eq!(
        journal.lock().expect("on").unsaved(),
        0,
        "nothing older waits"
    );
}

/// The first looks cannot take the HP of a player. Later ones can.
struct HeldAtFirst(Mutex<u8>);

impl ChannelOwner for HeldAtFirst {
    async fn collect(&self, journal: &ChannelJournal) {
        let look = {
            let mut looks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            *looks += 1;
            *looks
        };
        if look < 3 {
            journal.values_left_out();
        } else {
            journal
                .record_position(session(A), position(u64::from(look), 100))
                .expect("HP");
        }
    }

    fn report(&self, _: SaveReport) {}
}

/// A look that could not take the HP of a potion is not the last one of its round: the potion
/// would keep the round open, and an open round asks nobody.
#[tokio::test(start_paused = true)]
async fn a_potion_whose_look_was_held_is_looked_at_again() {
    for streams in [1, 3] {
        let (journal, store) = (journal(), Store::default());
        store.with(|durable| durable.streams = streams);
        let owner = HeldAtFirst(Mutex::new(0));
        load(&journal, A);
        heal(&journal, 1, A, &[50]);
        let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
        tokio::select! {
            _ = journal.run(&store, &owner, &sequencer, &shutdown) => panic!("the saver ended"),
            () = seconds(8) => {}
        }
        store.with(|durable| assert_eq!(durable.items, [id(1)], "{streams}"));
        assert!(!journal.owes_values(session(A).game_session));
        let looks = *owner.0.lock().unwrap_or_else(PoisonError::into_inner);
        assert!((3..=5).contains(&looks), "{looks} looks");
    }
}

/// The Ground is one owner of the store: a drop waits while another save under the lane is on its
/// way, and so does the later play of its Character. Who waits for a third one alone goes on.
#[tokio::test(start_paused = true)]
async fn one_save_under_the_lane_is_on_its_way() {
    let journal = journal();
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    drop_on(&journal, (1, A, 60), 1);
    assert_eq!(cut_items(&journal, 0), Some([1].map(id).to_vec()));
    drop_on(&journal, (2, B, 61), 9);
    act(&journal, 3, B, &[51]).expect("potion");
    act(&journal, 4, C, &[52]).expect("potion");
    assert_eq!(cut_items(&journal, 1), Some([4].map(id).to_vec()));
    assert_eq!(cut_items(&journal, 2), None);
    let until = {
        let list = journal.lock().expect("on");
        list.last_touching(&[session(C)], &[])
    };
    settle(&journal, 1, saved(1));
    {
        let list = journal.lock().expect("on");
        assert_eq!(list.reached_by(until, &[session(C)], &[]), Some(true));
        assert_eq!(list.reached_by(until, &[session(B)], &[]), None);
        assert_eq!(list.reached(until, &[session(C)]), None);
    }
    settle(&journal, 0, saved(1));
    assert_eq!(cut_items(&journal, 0), Some([2].map(id).to_vec()));
    assert_eq!(cut_items(&journal, 1), None, "B is on its way");
}

/// While a refused group is taken apart no other save begins, so its answer names the entry.
#[tokio::test(start_paused = true)]
async fn a_refused_group_is_taken_apart_alone() {
    let journal = journal();
    for actor in [A, B, C] {
        load(&journal, actor);
    }
    act(&journal, 1, A, &[50]).expect("potion");
    act(&journal, 2, A, &[51]).expect("potion");
    assert_eq!(cut_items(&journal, 0), Some([1, 2].map(id).to_vec()));
    act(&journal, 3, B, &[52]).expect("potion");
    assert_eq!(cut_items(&journal, 1), Some([3].map(id).to_vec()));
    settle(&journal, 0, SaveOutcome::Refused(item_changed(id(2))));
    act(&journal, 4, C, &[53]).expect("potion");
    assert_eq!(cut_items(&journal, 0), None, "another save is on its way");
    settle(&journal, 1, saved(1));
    assert_eq!(cut_items(&journal, 0), Some([1].map(id).to_vec()));
    assert_eq!(cut_items(&journal, 1), None);
    settle(&journal, 0, saved(1));
    for _ in 0..2 {
        assert_eq!(cut_items(&journal, 0), Some([2].map(id).to_vec()));
        settle(&journal, 0, SaveOutcome::Refused(item_changed(id(2))));
    }
    assert_eq!(journal.ending(session(A)), Some(Ended::Over));
    assert_eq!(cut_items(&journal, 0), Some([4].map(id).to_vec()));
}

/// Groups that share nothing are under way at once, and a missing answer of one of them changes
/// nothing for the others. Everything is there exactly once.
#[tokio::test(start_paused = true)]
async fn independent_groups_are_saved_at_once() {
    for fault in [
        None,
        Some(Fault::NotSent),
        Some(Fault::LostBefore),
        Some(Fault::LostAfter),
    ] {
        let (journal, store, owner) = (journal(), Store::default(), Owner::default());
        store.with(|durable| {
            (durable.streams, durable.latency) = (3, Duration::from_secs(1));
            durable.faults = fault.into_iter().collect();
        });
        let mut memory = Memory::new();
        for actor in [A, B, C] {
            load(&journal, actor);
        }
        drop_on(&journal, (1, A, 60), 1);
        act(&journal, 2, B, &[50]).expect("potion");
        act(&journal, 3, B, &[50]).expect("the same stack");
        act(&journal, 4, C, &[60, 50]).expect("on both");
        memory.kill(&journal, &[B], 5).expect("kill");
        beside(&journal, &store, &owner, seconds(12)).await;
        store.with(|durable| {
            let mut items = durable.items.clone();
            let place = |number| items.iter().position(|item| *item == id(number));
            assert!(place(2) < place(3) && place(3) < place(4) && place(1) < place(4));
            items.sort_unstable();
            assert_eq!(items, [1, 2, 3, 4].map(id), "{fault:?}");
            assert_eq!(durable.most_out, 2, "{fault:?}");
        });
        assert_eq!(store.total(B), 5, "{fault:?}");
        assert!(owner.dropped().is_empty());
    }
}

/// A save that waits for a slow writer of its Character holds up nobody else: who needs a later
/// entry saved gets it.
#[tokio::test(start_paused = true)]
async fn a_blocked_save_holds_up_only_its_own_character() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| durable.streams = 3);
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let mut memory = Memory::new();
    memory.kill(&journal, &[A], 10).expect("kill");
    let held = sequencer.acquire(session(A).character).await;
    tokio::select! {
        biased;
        end = journal.run(&store, &owner, &sequencer, &shutdown) => {
            unreachable!("the saver ended with {end:?}")
        }
        () = async {
            tokio::time::sleep(Duration::from_millis(5_100)).await;
            memory.kill(&journal, &[B], 10).expect("kill");
            let ready = journal.commit_first(&[session(B)], soon()).await;
            assert!(ready.is_ok(), "it waits for its own play only");
            drop(ready);
            assert_eq!((store.total(A), store.total(B)), (0, 10));
            drop(held);
            seconds(6).await;
            assert_eq!(store.total(A), 10);
        } => {}
    }
}

/// With the most connections there are, 63 players have each a save of his own at the same time.
#[tokio::test(start_paused = true)]
async fn sixty_three_players_are_saved_at_once() {
    let timing = Timing {
        group_items: 1,
        ..Timing::default()
    };
    let journal = ChannelJournal::new(true, scope(), generation(), rules(), timing);
    let (store, owner) = (Store::default(), Owner::default());
    store.with(|durable| {
        (durable.streams, durable.latency) = (SAVE_STREAMS, Duration::from_secs(1));
    });
    let players = u8::try_from(SAVE_STREAMS).expect("few");
    for player in 1..=players {
        load(&journal, player);
        act(&journal, player, player, &[180 + player]).expect("potion");
    }
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    shutdown.cancel();
    let end = journal.run(&store, &owner, &sequencer, &shutdown).await;
    assert_eq!(end, RunEnd::Saved);
    store.with(|durable| {
        assert_eq!(durable.items.len(), SAVE_STREAMS);
        assert_eq!(durable.most_out, SAVE_STREAMS, "one save in each stream");
    });
}

/// A newer owner is told once, however many saves were on their way, and every one of them has
/// its answer before the saver ends.
#[tokio::test(start_paused = true)]
async fn a_lost_scope_ends_every_stream() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| {
        (durable.streams, durable.latency) = (SAVE_STREAMS, Duration::from_secs(1));
        durable.faults = [Fault::LostRight, Fault::LostRight].into();
    });
    for actor in [A, B] {
        load(&journal, actor);
    }
    drop_on(&journal, (1, A, 60), 1);
    act(&journal, 2, B, &[50]).expect("potion");
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let end = journal.run(&store, &owner, &sequencer, &shutdown).await;
    assert_eq!(end, RunEnd::LostRight);
    store.with(|durable| {
        assert_eq!((durable.sends, durable.out.len()), (2, 0));
        assert!(durable.items.is_empty());
    });
    let told = |report: &&SaveReport| matches!(report, SaveReport::LostRight { .. });
    assert_eq!(owner.with(|reports| reports.iter().filter(told).count()), 1);
}

/// A planned stop saves the list with several streams as well.
#[tokio::test(start_paused = true)]
async fn a_planned_stop_drains_every_stream() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| (durable.streams, durable.latency) = (3, Duration::from_secs(1)));
    for actor in [A, B] {
        load(&journal, actor);
    }
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let play = async {
        drop_on(&journal, (1, A, 60), 1);
        act(&journal, 2, B, &[50]).expect("potion");
        // The first save is on its way, and more comes.
        tokio::time::sleep(Duration::from_millis(5_500)).await;
        act(&journal, 3, B, &[51]).expect("potion");
        shutdown.cancel();
    };
    let run = journal.run(&store, &owner, &sequencer, &shutdown);
    let (end, ()) = tokio::join!(run, play);
    assert_eq!(end, RunEnd::Saved);
    store.with(|durable| {
        durable.items.sort_unstable();
        assert_eq!(durable.items, [1, 2, 3].map(id));
    });
}

/// A newer value takes the place of the last one that waits for the present round. The round is
/// over then, or a planned stop would find nothing to send and still never begin the next one.
#[tokio::test(start_paused = true)]
async fn a_round_ends_when_its_last_value_is_replaced() {
    let journal = journal();
    let record = |sequence, x| journal.record_position(session(A), position(sequence, x));
    assert_eq!(record(1, 100), Ok(()));
    let in_round = || journal.lock().expect("on").in_round();
    journal.lock().expect("on").begin_round();
    assert!(in_round());
    assert_eq!(record(2, 101), Ok(()));
    assert!(!in_round());
}

/// An owner that keeps when it was asked.
#[derive(Default)]
struct Asked(Mutex<Vec<Instant>>);

impl ChannelOwner for Asked {
    async fn collect(&self, _: &ChannelJournal) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Instant::now());
    }

    fn report(&self, _: SaveReport) {}
}

/// Somebody always asks for an early save while another one is on its way, so the round never
/// ends. What nobody recorded is still asked for in time.
#[tokio::test(start_paused = true)]
async fn early_saves_do_not_put_off_the_values_of_everybody() {
    let (journal, store, owner) = (journal(), Store::default(), Asked::default());
    store.with(|durable| {
        durable.streams = 4;
        durable.latency = Duration::from_secs(1);
    });
    load(&journal, A);
    load(&journal, B);
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let begin = Instant::now();
    let play = async {
        for number in 1..=60_u8 {
            let actor = if number % 2 == 0 { A } else { B };
            act(&journal, number, actor, &[100 + number]).expect("potion");
            journal.save_early();
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    tokio::select! {
        _ = journal.run(&store, &owner, &sequencer, &shutdown) => panic!("the saver ended"),
        () = play => {}
    }
    let asked = owner.0.into_inner().unwrap_or_else(PoisonError::into_inner);
    let mut last = begin;
    for at in asked.into_iter().chain([Instant::now()]) {
        assert!(at - last <= Duration::from_secs(6), "{:?}", at - last);
        last = at;
    }
}

/// The drop of A waits for the save of what A did before. The later drop of B on the same cell
/// goes after it, because the stack of the cell is stored in this order.
#[tokio::test(start_paused = true)]
async fn drops_on_one_cell_are_saved_in_their_order() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    store.with(|durable| {
        durable.streams = 4;
        durable.latency = Duration::from_millis(200);
    });
    load(&journal, A);
    load(&journal, B);
    act(&journal, 1, A, &[50]).expect("potion");
    drop_on(&journal, (2, A, 60), 1);
    drop_on(&journal, (3, B, 61), 1);
    beside(&journal, &store, &owner, seconds(8)).await;
    store.with(|durable| assert_eq!(durable.items, [id(1), id(2), id(3)]));
}

/// The first read of the carried items is under way: the session is known, and an action that
/// commits by itself makes the read worthless.
#[test]
fn a_session_is_found_while_its_items_are_read() {
    let journal = journal();
    let read = journal.begin_carried_read(session(A)).expect("free");
    assert_eq!(
        journal.session_of(session(A).game_session),
        Some(session(A))
    );
    journal.forget_carried(session(A).character);
    assert_eq!(journal.session_of(session(A).game_session), None);
    assert!(!journal.keep_carried(read, Arc::new(inventory(0))));
}

/// The operator's save asks for the position that nobody recorded yet and waits until it is
/// durable, with one write connection and with several, long before the usual save is due.
#[tokio::test(start_paused = true)]
async fn the_save_of_everything_holds_the_present_values() {
    for streams in [1, 4] {
        let (journal, store) = (journal(), Store::default());
        store.with(|durable| {
            durable.streams = streams;
            durable.latency = Duration::from_millis(200);
        });
        load(&journal, B);
        let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
        let begin = Instant::now();
        let end = tokio::select! {
            _ = journal.run(&store, &Walker, &sequencer, &shutdown) => panic!("the saver ended"),
            end = async {
                act(&journal, 1, B, &[101]).expect("potion");
                journal.save_early();
                // The first save is under way, so the ask comes in the middle of a round.
                tokio::time::sleep(Duration::from_millis(100)).await;
                act(&journal, 2, B, &[101]).expect("potion");
                journal.save_all(soon()).await
            } => end,
        };
        let at = match end {
            SavedAll::Saved { at } => Some(at),
            _ => None,
        }
        .expect("the ask saves everything");
        assert!(at >= begin + Duration::from_millis(100));
        store.with(|durable| {
            assert_eq!(durable.positions[&session(A).character], 100);
            assert_eq!(durable.items, [1, 2].map(id));
        });
    }
}

/// A save that cannot be proven is never called one.
#[tokio::test(start_paused = true)]
async fn the_save_of_everything_tells_what_it_did_not_save() {
    let (journal, store, owner) = (journal(), Store::default(), Owner::default());
    load(&journal, A);
    store.with(|durable| durable.down_until = Some(Instant::now() + Duration::from_secs(3)));
    beside(&journal, &store, &owner, async {
        act(&journal, 1, A, &[101]).expect("potion");
        assert_eq!(journal.save_all(soon()).await, SavedAll::Unsaved(1));
        seconds(2).await;
        store.with(|durable| durable.bad_item = Some(id(2)));
        act(&journal, 2, A, &[101]).expect("potion");
        assert_eq!(journal.save_all(soon()).await, SavedAll::Refused(1));
        let again = journal.save_all(soon()).await;
        assert!(matches!(again, SavedAll::Saved { .. }), "{again:?}");
    })
    .await;
    let off = ChannelJournal::new(false, scope(), generation(), rules(), Timing::default());
    assert_eq!(off.save_all(soon()).await, SavedAll::Off);
}

/// An owner that reads somebody and then needs a moment for the others. The first look misses one.
#[derive(Default)]
struct Slow(std::sync::atomic::AtomicUsize);

impl ChannelOwner for Slow {
    async fn collect(&self, journal: &ChannelJournal) {
        if self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            journal.values_left_out();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    fn report(&self, _: SaveReport) {}
}

#[tokio::test(start_paused = true)]
async fn the_save_of_everything_looks_again_and_tells_when_its_look_began() {
    let (journal, store, owner) = (journal(), Store::default(), Slow::default());
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let asked = Instant::now();
    let end = tokio::select! {
        _ = journal.run(&store, &owner, &sequencer, &shutdown) => panic!("the saver ended"),
        end = journal.save_all(soon()) => end,
    };
    let SavedAll::Saved { at } = end else {
        unreachable!("not saved: {end:?}")
    };
    assert!(at > asked, "the first look left somebody out");
    assert!(at.elapsed() >= Duration::from_millis(200));
}

/// An owner that never reaches everybody.
struct Late;

impl ChannelOwner for Late {
    async fn collect(&self, journal: &ChannelJournal) {
        journal.values_left_out();
    }

    fn report(&self, _: SaveReport) {}
}

#[tokio::test(start_paused = true)]
async fn the_save_of_everything_needs_the_values_of_everybody() {
    let (journal, store) = (journal(), Store::default());
    let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
    let end = tokio::select! {
        _ = journal.run(&store, &Late, &sequencer, &shutdown) => panic!("the saver ended"),
        end = journal.save_all(soon()) => end,
    };
    assert_eq!(end, SavedAll::Unsaved(0));
}

fn heal(journal: &ChannelJournal, number: u8, actor: u8, touches: &[u8]) {
    let from = journal
        .carried(session(actor))
        .expect("the carried items are known");
    journal
        .record_item(
            item(number, actor, touches).with_values(),
            &from,
            inventory(u16::from(number)),
        )
        .expect("a potion");
}

fn places(save: &ChannelSave) -> Vec<i32> {
    let batch = save.batch.as_ref();
    batch.map_or_else(Vec::new, |batch| {
        let saves = batch.characters.iter();
        saves
            .filter_map(|save| save.position.as_ref())
            .map(|value| value.record.cell.x)
            .collect()
    })
}

/// Two potions of one stack cannot share a save. The HP of the first one is saved with the first,
/// and that of the second with the second.
#[tokio::test(start_paused = true)]
async fn each_potion_is_saved_with_its_healing() {
    let journal = journal();
    load(&journal, A);
    heal(&journal, 1, A, &[50]);
    assert!(journal.owes_values(session(A).game_session));
    assert!(cut(&journal, 0).is_none(), "the healing did not come yet");
    journal
        .record_position(session(A), position(1, 11))
        .expect("HP");
    assert!(!journal.owes_values(session(A).game_session));
    heal(&journal, 2, A, &[50]);
    journal
        .record_position(session(A), position(2, 12))
        .expect("HP");
    let first = cut(&journal, 0).expect("the first");
    assert_eq!((first.items.len(), places(&first)), (1, vec![11]));
    settle(&journal, 0, saved(1));
    let second = cut(&journal, 0).expect("the second");
    assert_eq!((second.items.len(), places(&second)), (1, vec![12]));
    settle(&journal, 0, saved(1));
    assert_eq!(journal.lock().expect("on").unsaved(), 0);
}

/// The healing may come after the round began. It still goes with its potion.
#[tokio::test(start_paused = true)]
async fn a_round_takes_the_healing_that_came_after_it_began() {
    let journal = journal();
    load(&journal, A);
    heal(&journal, 1, A, &[50]);
    journal.lock().expect("on").begin_round();
    journal
        .record_conditions(session(A), conditions())
        .expect("conditions");
    journal
        .record_position(session(A), position(1, 11))
        .expect("HP");
    let save = journal
        .lock()
        .expect("on")
        .cut(0, true, &mut new_id)
        .expect("both");
    assert_eq!((save.items.len(), places(&save)), (1, vec![11]));
}

/// A potion whose healing could not be taken waits for the next look. It is never saved alone.
#[tokio::test(start_paused = true)]
async fn a_potion_is_never_saved_without_its_healing() {
    let journal = journal();
    load(&journal, A);
    heal(&journal, 1, A, &[50]);
    seconds(3).await;
    assert!(cut(&journal, 0).is_none(), "the healing did not come yet");
    // A look from before the potion does not show its healing.
    journal
        .record_position_since(
            session(A),
            position(1, 10),
            Instant::now(),
            Instant::now()
                .checked_sub(Duration::from_secs(4))
                .expect("before"),
        )
        .expect("an old look");
    assert!(cut(&journal, 0).is_none());
    journal
        .record_position(session(A), position(2, 11))
        .expect("HP");
    let save = cut(&journal, 0).expect("both");
    assert_eq!((save.items.len(), places(&save)), (1, vec![11]));
}

/// A hold takes no new place. The potion that waits gets its healing all the same, or neither
/// would ever be saved.
#[tokio::test(start_paused = true)]
async fn the_healing_of_a_potion_comes_during_a_hold() {
    let journal = journal();
    load(&journal, A);
    heal(&journal, 1, A, &[50]);
    seconds(11).await;
    assert_eq!(journal.play(), Play::Held);
    assert_eq!(
        journal.record_position(session(A), position(1, 11)),
        Err(NotRecorded::Held)
    );
    let save = cut(&journal, 0).expect("both");
    assert_eq!((save.items.len(), places(&save)), (1, vec![11]));
    settle(&journal, 0, saved(1));
    assert_eq!(journal.lock().expect("on").unsaved(), 0);
}

/// The refusal of a group names one potion. It goes alone next, still with its healing.
#[tokio::test(start_paused = true)]
async fn a_potion_that_is_looked_at_alone_keeps_its_healing() {
    let journal = journal();
    for actor in [A, B] {
        load(&journal, actor);
        heal(&journal, actor, actor, &[50 + actor]);
        journal
            .record_position(session(actor), position(1, i32::from(actor)))
            .expect("HP");
    }
    let both = cut(&journal, 0).expect("both");
    assert_eq!((both.items.len(), places(&both).len()), (2, 2));
    let refusal = SaveRefusal {
        characters: Vec::new(),
        item: Some(id(A)),
        reason: SaveRefusalReason::ItemChanged,
    };
    settle(&journal, 0, SaveOutcome::Refused(refusal));
    let alone = cut(&journal, 0).expect("alone");
    assert_eq!(alone.items.len(), 1);
    assert_eq!(places(&alone), [i32::from(A)]);
}

/// One item action with many places that never end within their time is made smaller as well.
#[tokio::test(start_paused = true)]
async fn a_slow_group_with_one_item_is_halved() {
    let journal = journal();
    load(&journal, A);
    act(&journal, 1, A, &[50]).expect("potion");
    for actor in 2..=9 {
        journal
            .record_position(session(actor), position(1, i32::from(actor)))
            .expect("place");
    }
    for _ in 0..3 {
        let save = cut(&journal, 0).expect("all");
        assert_eq!((save.items.len(), places(&save).len()), (1, 8));
        settle(&journal, 0, SaveOutcome::Retry);
    }
    let first = cut(&journal, 0).expect("the item");
    assert_eq!((first.items.len(), places(&first).len()), (1, 0));
    settle(&journal, 0, saved(1));
    assert!(places(&cut(&journal, 0).expect("a part")).len() < 8);
}

/// A group of places that never ends within its time is sent in halves.
#[tokio::test(start_paused = true)]
async fn a_slow_group_of_values_is_halved() {
    let journal = journal();
    for actor in 1..=8 {
        journal
            .record_position(session(actor), position(1, i32::from(actor)))
            .expect("place");
    }
    for _ in 0..3 {
        assert_eq!(places(&cut(&journal, 0).expect("all")).len(), 8);
        settle(&journal, 0, SaveOutcome::Retry);
    }
    assert_eq!(places(&cut(&journal, 0).expect("half")).len(), 4);
}

/// A session whose play was refused is known as one until its release.
#[tokio::test(start_paused = true)]
async fn a_dropped_session_is_known_until_its_release() {
    let journal = journal();
    load(&journal, A);
    act(&journal, 1, A, &[50]).expect("potion");
    let own = session(A).game_session;
    for _ in 0..2 {
        assert!(!journal.went_back(own));
        assert!(cut(&journal, 0).is_some());
        settle(&journal, 0, SaveOutcome::Refused(item_changed(id(1))));
    }
    assert!(journal.went_back(own));
    journal.lock().expect("on").released(session(A));
    assert!(!journal.went_back(own));
}
