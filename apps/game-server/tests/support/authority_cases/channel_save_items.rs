//! Items beside the background save (DUR-02 section 6.1, DUR-03 section 9): the real list, the
//! real saver and the real item writers on PostgreSQL.
//!
//! Every ItemInstanceId is one item. After each crash the whole set of live ids in memory, with
//! amount and holder, is compared with the whole set in the database, and
//! `game_item_custody_findings()` must be empty: no id twice, none lost, none without an owner.
//! The process "crashes" when its future is dropped; a database crash is a killed server process.
use crate::channel_batch::{position, rules};
use crate::corpse_transfer_postgres_cases::{
    SECOND_CHARACTER, SECOND_SESSION, command_of, equip_backpack, loot_facts, mint_corpse,
    put_loot, seed_second_character, set_materialized_ago, take, typed,
};
use crate::domain::{CharacterId, CharacterRevision};
use crate::durability::channel_batch::{
    DurableChannelStore, GroupLimits, MAX_GROUP_TIME, SaveRefusalReason, SaveSession,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_equipment::{
    assert_equipment_authority_in_transaction, initialize_equipment_in_transaction,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::item_loop_move::queued::{
    CarriedMove, MoveIds, PlannedMove, plan_carried_move, plan_dropped_pickup,
};
use crate::durability::item_loop_move::{
    ItemLoopContent, LoopDestination, LoopGround, LoopMoveRequest,
};
use crate::durability::item_mint::queued::{PlannedKillCorpse, UnsavedRoots};
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, CorpseContainerPlacement, CorpseLootMintRequest,
    GroundPlacement, ItemMintCause, ItemMintRequest, TypedDefinitionRef,
};
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_queue::{
    QueuedFuture, QueuedItem, QueuedItemWrite, QueuedWriteContext,
};
use crate::durability::item_transfer::queued::{
    CorpseLoot, LastingCapacity, LootFacts, LootIds, carried_limit, plan_corpse_loot,
};
use crate::durability::item_transfer::{
    CurrentCharacterItemFence, ItemDefinitionFacts, ItemStackClass, ItemTransferOutcome,
    ItemWeightLookup, ItemWeightRefused,
};
use crate::durability::item_use::queued::QueuedUse;
use crate::durability::item_use::{
    ItemUseFlaskPlan, ItemUseInventory, ItemUseKind, ItemUseRequest,
};
use crate::durability::item_weight_lookup::TEST_WEIGHTS;
use crate::durability::player_death_items::PlayerDeathDropCause;
use crate::durability::player_trade::{PlayerTradeContent, PlayerTradeRequest, TradeParticipant};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    RuntimeScopeAssignmentWriter,
};
use crate::durability::spell_owner_commit::{SpellLane, SpellLanePermit};
use crate::durability::{
    CheckoutOutcome, DurabilityRoot, WriteSettings, with_commit_transport_loss,
    with_single_stalled_commit_response,
};
use crate::foundation::{
    ChannelId, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration,
    WorldId,
};
use crate::gameplay_transport::channel_journal::{
    ChannelJournal, ChannelOwner, NotReady, NotRecorded, Play, RunEnd, SaveReport, Timing,
};
use crate::item_transfer_postgres_cases::{
    BACKPACK, CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, id,
    runtime, to_backpack, uuid_text,
};
use crate::player_death_item_primitives::{death, request as death_item};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_economy::player_trade::TradeFlag;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use tokio::time::Instant;

const BAG: &str = "fixture:b3.bag";
const COIN: &str = "fixture:b3.coin";
const STONE: &str = "fixture:b3.stone";
const FLASK: &str = "oteryn:item.tibia.i285";
const DIGEST: [u8; 32] = [1; 32];
/// A free Ground cell (x=5, y=6, floor=7).
const CELL: [u8; 10] = [0, 0, 0, 5, 0, 0, 0, 6, 0, 7];
const OTHER_CHANNEL: u8 = 44;

// ---- the players ----

/// One session of a Character on a Channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Who {
    character: u8,
    session: u8,
    lease: u64,
    channel: u8,
}

const A: Who = Who {
    character: CHARACTER,
    session: SESSION,
    lease: 1,
    channel: CHANNEL,
};
const B: Who = Who {
    character: SECOND_CHARACTER,
    session: SECOND_SESSION,
    lease: 1,
    channel: CHANNEL,
};

impl Who {
    fn place(self) -> String {
        uuid_text(id(self.character))
    }

    fn save(self) -> TestResult<SaveSession> {
        Ok(SaveSession {
            character: CharacterId::from_bytes(id(self.character)).map_err(debug)?,
            game_session: GameSessionId::decode(&id(self.session)).map_err(debug)?,
            lease_generation: self.lease,
        })
    }

    fn fence(self) -> TestResult<CurrentCharacterItemFence> {
        Ok(CurrentCharacterItemFence {
            character_id: CharacterId::from_bytes(id(self.character)).map_err(debug)?,
            game_session_id: GameSessionId::decode(&id(self.session)).map_err(debug)?,
            connection_generation: ConnectionGeneration::new(1).map_err(debug)?,
            character_lease_generation: self.lease,
            runtime_scope: scope_of(self.channel)?,
            scope_ownership_generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        })
    }
}

fn scope_of(channel: u8) -> TestResult<RuntimeScopeRefV1> {
    Ok(RuntimeScopeRefV1::channel(
        WorldId::decode(&id(WORLD)).map_err(debug)?,
        ChannelId::decode(&id(channel)).map_err(debug)?,
    ))
}

// ---- the content ----

/// A backpack of 20, bags of 2, coins that stack to 100 and plain stones. Everything weighs 1.
struct Content;

fn facts_of(key: &str) -> Option<(ItemStackClass, Option<u32>)> {
    match key {
        BACKPACK => Some((ItemStackClass::NonStackable, Some(20))),
        BAG => Some((ItemStackClass::NonStackable, Some(2))),
        COIN => Some((
            ItemStackClass::Stackable {
                proven_maximum: Some(100),
            },
            None,
        )),
        STONE => Some((ItemStackClass::NonStackable, None)),
        _ => None,
    }
}

impl ItemWeightLookup for Content {
    fn generation_digest(&self) -> [u8; 32] {
        [0xD1; 32]
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        match self.loop_facts(definition) {
            Some(_) => Ok(1),
            // The loot of a corpse.
            None => TEST_WEIGHTS.weight_of(definition),
        }
    }
}

impl ItemLoopContent for Content {
    fn loop_content_digest(&self) -> [u8; 32] {
        DIGEST
    }

    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        if definition.family != "Item" || definition.revision_ref != "definition-r1" {
            return None;
        }
        let (stack, container_capacity) = facts_of(&definition.production_key)?;
        Some(ItemDefinitionFacts {
            weight: Some(1),
            definition: definition.clone(),
            stack,
            container_capacity,
            container_slot_equip_pattern: container_capacity.is_some(),
        })
    }
}

impl PlayerTradeContent for Content {
    fn player_trade_flags(&self, _: &TypedDefinitionRef) -> Option<(TradeFlag, bool)> {
        Some((TradeFlag::Unknown, true))
    }
}

// ---- one process ----

/// What the Channel holds in memory for the saver: who plays, and a step that all of them take
/// together, so a save that held only one of them would show.
struct Owner {
    who: RefCell<Vec<Who>>,
    step: Cell<i32>,
    /// An item action runs. The writers of items refuse a busy holder instead of waiting.
    quiet: Cell<bool>,
    reports: RefCell<Vec<SaveReport>>,
}

impl Owner {
    fn new(who: &[Who]) -> Self {
        Self {
            who: RefCell::new(who.to_vec()),
            step: Cell::new(0),
            quiet: Cell::new(false),
            reports: RefCell::new(Vec::new()),
        }
    }

    /// Everybody takes one step at the same moment of play.
    fn walk(&self, journal: &ChannelJournal) {
        let step = self.step.get() + 1;
        self.step.set(step);
        for who in self.who.borrow().iter() {
            record(journal, *who, step).ok();
        }
    }

    fn sessions(&self) -> TestResult<Vec<SaveSession>> {
        self.who.borrow().iter().map(|who| who.save()).collect()
    }

    fn count(&self, matches: impl Fn(&SaveReport) -> bool) -> usize {
        self.reports
            .borrow()
            .iter()
            .filter(|report| matches(report))
            .count()
    }
}

fn record(journal: &ChannelJournal, who: Who, step: i32) -> Result<(), NotRecorded> {
    let sequence = u64::try_from(step).expect("steps count up");
    journal.record_position(
        who.save().expect("fixture session"),
        position(sequence, step).expect("fixture position"),
    )
}

impl ChannelOwner for Owner {
    async fn collect(&self, journal: &ChannelJournal) {
        if !self.quiet.get() {
            self.walk(journal);
        }
    }

    fn report(&self, report: SaveReport) {
        self.reports.borrow_mut().push(report);
    }
}

fn journal_of(channel: u8, save: Duration) -> TestResult<ChannelJournal> {
    Ok(ChannelJournal::new(
        true,
        scope_of(channel)?,
        ScopeOwnershipGeneration::new(1).map_err(debug)?,
        Some(Arc::new(rules()?)),
        Timing {
            save,
            ..Timing::default()
        },
    ))
}

const OFTEN: Duration = Duration::from_millis(50);
/// Only what asks for an early save is saved.
const RARELY: Duration = Duration::from_secs(3_600);

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

async fn until(what: &str, mut ready: impl AsyncFnMut() -> TestResult<bool>) -> TestResult {
    let end = Instant::now() + Duration::from_secs(60);
    while !ready().await? {
        if Instant::now() >= end {
            return Err(format!("still waiting for {what}").into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok(())
}

/// The database with two Characters, and the item rules of both.
struct Stage<'a, 'f, 's> {
    h: &'a Harness,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
}

/// One item action, as the server would send it again after a lost answer.
#[derive(Clone)]
enum Action {
    Move(Who, u64, LoopMoveRequest),
    /// A whole entry of a corpse into the backpack.
    Take(Who, u64, [u8; 16]),
    Trade(Box<PlayerTradeRequest>),
}

/// Memory: every live id with its amount and its holder.
type Items = BTreeMap<String, (i64, String)>;

impl Stage<'_, '_, '_> {
    /// Run `play` beside the saver. The process is gone when it returns: nothing is stopped or
    /// saved in order.
    async fn beside<T>(
        &self,
        journal: &ChannelJournal,
        owner: &Owner,
        play: impl Future<Output = TestResult<T>>,
    ) -> TestResult<T> {
        self.beside_on(&self.h.root, journal, owner, play).await
    }

    /// As [`Self::beside`], with the saver on another root, whose authority this stage has.
    async fn beside_on<T>(
        &self,
        root: &DurabilityRoot,
        journal: &ChannelJournal,
        owner: &Owner,
        play: impl Future<Output = TestResult<T>>,
    ) -> TestResult<T> {
        let store = DurableChannelStore::new(root, self.authority, &self.h.node);
        let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
        tokio::select! {
            biased;
            result = play => result,
            end = journal.run(&store, owner, &sequencer, &shutdown) => {
                Err(format!("the saver ended with {end:?}").into())
            }
        }
    }

    /// Run `play` beside the saver, then stop as planned.
    async fn to_the_end(
        &self,
        journal: &ChannelJournal,
        owner: &Owner,
        play: impl Future<Output = TestResult>,
    ) -> TestResult<RunEnd> {
        let store = DurableChannelStore::new(&self.h.root, self.authority, &self.h.node);
        let (sequencer, shutdown) = (CharacterRevisionSequencer::new(), CancellationToken::new());
        let (end, played) =
            tokio::join!(journal.run(&store, owner, &sequencer, &shutdown), async {
                let played = play.await;
                shutdown.cancel();
                played
            });
        played.map(|()| end)
    }

    /// Commit first, for both players: their play is saved, then the action commits by itself.
    /// `lost` withholds the answer of its COMMIT.
    async fn act(
        &self,
        journal: &ChannelJournal,
        owner: &Owner,
        action: &Action,
        lost: bool,
    ) -> TestResult {
        owner.walk(journal);
        owner.quiet.set(true);
        let result = async {
            let frozen = journal
                .commit_first(&owner.sessions()?, soon())
                .await
                .map_err(debug)?;
            let result = self.send(action, lost).await;
            drop(frozen);
            result
        }
        .await;
        owner.quiet.set(false);
        result
    }

    async fn send(&self, action: &Action, lost: bool) -> TestResult {
        let (h, authority) = (self.h, self.authority);
        match action {
            Action::Move(who, command, request) => {
                let fence = who.fence()?;
                let permit = SpellLanePermit::of_fresh_scope(fence.runtime_scope).await?;
                maybe_lost(
                    lost,
                    0,
                    h.root.commit_item_loop_move(
                        &permit,
                        authority,
                        &h.node,
                        &fence,
                        command_of(who.session, *command)?,
                        &Content,
                        request.clone(),
                    ),
                )
                .await?
                .map_err(debug)?;
            }
            Action::Take(who, command, item) => {
                let fence = who.fence()?;
                let permit = SpellLanePermit::of_fresh_scope(fence.runtime_scope).await?;
                let mut candidate = h
                    .root
                    .freeze_item_transfer(
                        authority,
                        &h.node,
                        fence,
                        take(who.session, *command, *item)?,
                        &TEST_WEIGHTS,
                    )
                    .await
                    .map_err(debug)?;
                // Its first COMMIT only counts the attempt.
                maybe_lost(
                    lost,
                    1,
                    h.root.commit_item_transfer(
                        &permit,
                        authority,
                        &h.node,
                        fence,
                        &mut candidate,
                        &TEST_WEIGHTS,
                    ),
                )
                .await
                .map_err(debug)?;
            }
            Action::Trade(request) => {
                let permit = SpellLanePermit::of_fresh_scope(scope_of(CHANNEL)?).await?;
                maybe_lost(
                    lost,
                    0,
                    h.root.exchange_player_trade(
                        &permit,
                        authority,
                        &h.node,
                        [A.fence()?, B.fence()?],
                        &Content,
                        (**request).clone(),
                    ),
                )
                .await?
                .map_err(debug)?;
            }
        }
        Ok(())
    }

    /// The trade of one direct backpack item of each side.
    async fn trade(&self, round: u8, items: [[u8; 16]; 2]) -> TestResult<Action> {
        let h = self.h;
        let last = u64::MAX - 2 * u64::from(round);
        let fences = [A.fence()?, B.fence()?];
        let commands = [
            command_of(A.session, last)?,
            command_of(B.session, last - 1)?,
        ];
        let [first, second] = h
            .root
            .observe_player_trade(self.authority, &h.node, fences, commands, items, DIGEST)
            .await?
            .map_err(debug)?;
        let tag = 180 + 3 * round;
        Ok(Action::Trade(Box::new(PlayerTradeRequest {
            pair: command_of(B.session, 70 + u64::from(round))?,
            occurrence_id: id(tag),
            transaction_id: id(tag + 1),
            event_id: id(tag + 2),
            occurred_at_unix_ms: 1_800_000_000_000,
            participants: [
                TradeParticipant {
                    accepted: fences[0],
                    command: commands[0],
                    leaf: first,
                },
                TradeParticipant {
                    accepted: fences[1],
                    command: commands[1],
                    leaf: second,
                },
            ],
            content_digest: DIGEST,
            weight_digest: Content.generation_digest(),
            node_id: *h.node.fact().node_id().as_bytes(),
            node_registration_revision: h.node.fact().registration_revision(),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
        })))
    }

    /// Mint on the Ground and carry into the backpack of `who`.
    async fn carry(&self, who: Who, n: u64, key: &str, quantity: u32) -> TestResult<[u8; 16]> {
        let item = self.h.mint(self.authority, key, quantity).await?;
        let definition = typed("Item", key, "definition-r1");
        let (stack, _) = facts_of(key).ok_or("unknown fixture item")?;
        let facts = ItemDefinitionFacts {
            weight: Some(1),
            definition,
            stack,
            container_capacity: None,
            container_slot_equip_pattern: false,
        };
        let request = to_backpack(command_of(who.session, n)?, item, facts);
        match self
            .h
            .transfer(self.authority, who.fence()?, request)
            .await
            .map_err(debug)?
        {
            ItemTransferOutcome::Committed(_) => Ok(item),
            other => Err(format!("expected a commit, got {other:?}").into()),
        }
    }

    /// Activate the content of `channel` and give this test the right to do so.
    async fn activate(&self, channel: u8) -> TestResult {
        sqlx::query(
            "INSERT INTO game_control_scope_grants \
             VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
        )
        .bind(id(WORLD).as_slice())
        .bind(id(channel).as_slice())
        .execute(&self.h.pool)
        .await?;
        sqlx::query(
            "SELECT game_content_record_activation(encode($1,'hex')::uuid, \
             encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)",
        )
        .bind(id(WORLD).as_slice())
        .bind(id(channel).as_slice())
        .bind(DIGEST.as_slice())
        .bind([2_u8; 32].as_slice())
        .bind([3_u8; 32].as_slice())
        .execute(&self.h.pool)
        .await?;
        Ok(())
    }

    async fn initialize_equipment(&self, who: Who) -> TestResult {
        let mut tx = self.h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let equipment = assert_equipment_authority_in_transaction(
            &mut tx,
            &self.h.root,
            self.authority,
            &self.h.node,
            &who.fence()?,
            command_of(who.session, 90)?,
            DIGEST,
        )
        .await
        .map_err(debug)?;
        initialize_equipment_in_transaction(&mut tx, &equipment)
            .await
            .map_err(debug)?;
        tx.commit().await?;
        Ok(())
    }

    /// Every live id in the database with its amount and holder. An id in two places has both.
    async fn stored(&self) -> TestResult<Items> {
        let rows: Vec<(String, i64, String)> = sqlx::query_as(
            "WITH RECURSIVE held(item, holder) AS ( \
                 SELECT item_instance_id, 'ground'::text FROM game_item_ground_locations \
                 UNION ALL \
                 SELECT item_instance_id, 'corpse' FROM game_item_corpse_container_entries \
                 UNION ALL \
                 SELECT item_instance_id, character_id::text FROM game_item_container_slots \
                 UNION ALL \
                 SELECT item_instance_id, character_id::text FROM game_item_container_entries \
                 UNION ALL \
                 SELECT n.item_instance_id, h.holder FROM game_item_nested_entries n \
                   JOIN held h ON h.item = n.parent_item_instance_id) \
             SELECT i.item_instance_id::text, i.quantity, \
                    COALESCE(string_agg(h.holder, '+' ORDER BY h.holder), 'nowhere') \
               FROM game_item_instances i LEFT JOIN held h ON h.item = i.item_instance_id \
              WHERE i.lifecycle = 1 GROUP BY i.item_instance_id, i.quantity",
        )
        .fetch_all(&self.h.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(item, quantity, holder)| (item, (quantity, holder)))
            .collect())
    }

    /// Every live id, sorted.
    async fn ids(&self) -> TestResult<Vec<String>> {
        Ok(self.stored().await?.into_keys().collect())
    }

    async fn findings(&self) -> TestResult<Vec<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT item_instance_id::text, finding FROM game_item_custody_findings()",
        )
        .fetch_all(&self.h.pool)
        .await?)
    }

    /// The whole set of ids in memory is the whole set in the database.
    async fn same(&self, memory: &Items, when: &str) -> TestResult {
        assert_eq!(&self.stored().await?, memory, "{when}");
        let findings = self.findings().await?;
        assert!(findings.is_empty(), "{when}: {findings:?}");
        Ok(())
    }

    /// The step in the saved position of `who`, or -1.
    async fn step(&self, who: Who) -> TestResult<i32> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(max(tile_x), -1)::int FROM game_character_last_positions \
              WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(id(who.character).as_slice())
        .fetch_one(&self.h.pool)
        .await?)
    }

    /// The saved step of both players. A save never holds only one of them.
    async fn common_step(&self) -> TestResult<i32> {
        let (a, b): (i32, i32) = sqlx::query_as(
            "SELECT COALESCE(max(tile_x) FILTER (WHERE character_id = encode($1,'hex')::uuid), -1)::int, \
                    COALESCE(max(tile_x) FILTER (WHERE character_id = encode($2,'hex')::uuid), -1)::int \
               FROM game_character_last_positions",
        )
        .bind(id(A.character).as_slice())
        .bind(id(B.character).as_slice())
        .fetch_one(&self.h.pool)
        .await?;
        assert_eq!(a, b, "a save held one Character without the other");
        Ok(a)
    }

    async fn saved_up_to(&self, step: i32) -> TestResult {
        until("the save", async || Ok(self.common_step().await? >= step)).await
    }

    /// As [`Self::saved_up_to`], while one of them has left or logs in again.
    async fn each_saved_up_to(&self, step: i32) -> TestResult {
        until("the save of each player", async || {
            Ok(self.step(A).await? >= step && self.step(B).await? >= step)
        })
        .await
    }

    /// End the session `old` and start `new` for the same Character, as the login does.
    async fn swap(&self, old: Who, new: Who) -> TestResult {
        let (old_session, new_session) = (uuid_text(id(old.session)), uuid_text(id(new.session)));
        let character = uuid_text(id(old.character));
        for statement in [
            format!(
                "UPDATE game_durability_reconnect_sessions SET session_state = 3 \
                  WHERE game_session_id = '{old_session}'"
            ),
            format!(
                "INSERT INTO game_durability_reconnect_sessions(\
                   game_session_id,account_id,character_id,world_id,runtime_scope_kind,\
                   runtime_scope_world_id,runtime_scope_channel_id,control_loss_epoch,\
                   original_grace_deadline,predecessor_generation,character_lease_generation,\
                   scope_ownership_generation,current_generation,current_transport_ref,session_state) \
                 SELECT '{new_session}',account_id,character_id,world_id,runtime_scope_kind,\
                   runtime_scope_world_id,'{}',control_loss_epoch,\
                   original_grace_deadline,predecessor_generation,{},\
                   scope_ownership_generation,1,decode(repeat('{:02x}',16),'hex'),1 \
                   FROM game_durability_reconnect_sessions WHERE game_session_id = '{old_session}'",
                uuid_text(id(new.channel)),
                new.lease,
                new.session,
            ),
            format!(
                "UPDATE game_durability_admission_account_guards \
                    SET holder_game_session_id = '{new_session}' \
                  WHERE holder_game_session_id = '{old_session}'"
            ),
            format!(
                "UPDATE game_durability_admission_character_guards \
                    SET holder_game_session_id = '{new_session}', lease_generation = {} \
                  WHERE character_id = '{character}'",
                new.lease
            ),
        ] {
            self.h.tamper(&statement).await?;
        }
        Ok(())
    }

    /// Let the node of this test own a second Channel, ready and with the same content.
    async fn own_other_channel(&self) -> TestResult {
        let h = self.h;
        sqlx::query(
            "INSERT INTO game_control_scope_grants (control_role, world_id, channel_id, operation) \
             VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1)",
        )
        .bind(id(WORLD).as_slice())
        .bind(id(OTHER_CHANNEL).as_slice())
        .execute(&h.pool)
        .await?;
        let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "item-transfer-writer")
            .await
            .map_err(debug)?;
        let assigned = writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([8_u8; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Assign {
                    scope: scope_of(OTHER_CHANNEL)?,
                    target: h.node.fact(),
                },
            })
            .await
            .map_err(debug)?;
        let AssignmentOutcome::Committed(receipt) = assigned else {
            return Err(format!("unexpected assignment outcome: {assigned:?}").into());
        };
        assert_eq!(receipt.assignment.ownership_generation, 1);
        // The readiness of the first Channel, under the key of the second: kind, World, Channel.
        h.tamper(&format!(
            "INSERT INTO game_durability_admission_runtime_guards \
             SELECT overlay(scope_key placing decode('{}','hex') from 18), ownership_generation, \
                    ready, publication_revision, source_authority, source_revision, \
                    decision_identity, source_observed_at, clock_uncertainty_seconds, change_json \
               FROM game_durability_admission_runtime_guards \
              WHERE substring(scope_key from 18) = decode('{}','hex')",
            uuid_text(id(OTHER_CHANNEL)).replace('-', ""),
            uuid_text(id(CHANNEL)).replace('-', ""),
        ))
        .await?;
        self.activate(OTHER_CHANNEL).await
    }

    // ---- killed server processes ----

    /// The server process that reaches one of `points` ends there, as in a database crash.
    async fn arm(&self, points: &[(&str, &str)]) -> TestResult {
        for (table, trigger) in points {
            self.execute(format!(
                "CREATE {trigger} EXECUTE FUNCTION channel_save_kill()"
            ))
            .await
            .map_err(|error| format!("{table}: {error}"))?;
        }
        Ok(())
    }

    /// Back to a healthy database, after its restart.
    async fn disarm(&self, points: &[(&str, &str)]) -> TestResult {
        for (table, _) in points {
            self.execute(format!("DROP TRIGGER channel_save_kill ON {table}"))
                .await?;
        }
        self.h.root.await_ready().await?;
        Ok(())
    }

    async fn execute(&self, statement: String) -> TestResult {
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(&self.h.pool)
            .await?;
        Ok(())
    }

    async fn kills(&self) -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT CASE WHEN is_called THEN last_value ELSE 0 END FROM channel_save_kills",
        )
        .fetch_one(&self.h.pool)
        .await?)
    }
}

/// Withhold the answer of the COMMIT after `skip` others, when `lost` is set.
async fn maybe_lost<T>(lost: bool, skip: usize, commit: impl Future<Output = T>) -> T {
    if !lost {
        return commit.await;
    }
    let (result, reached) = with_single_stalled_commit_response(skip, commit).await;
    assert!(reached, "no COMMIT was answered late");
    result
}

fn drop_on_ground(item: [u8; 16]) -> LoopMoveRequest {
    LoopMoveRequest {
        item,
        count: None,
        pickup_cell: None,
        destination: LoopDestination::Ground(LoopGround {
            spatial_position: CELL.to_vec(),
            map_revision: "map-1".into(),
            content_revision: "content-1".into(),
            placement_context: id(6).to_vec(),
        }),
    }
}

fn pick_up(item: [u8; 16]) -> LoopMoveRequest {
    LoopMoveRequest {
        item,
        count: None,
        pickup_cell: Some(CELL.to_vec()),
        destination: LoopDestination::MainBackpack,
    }
}

fn into(item: [u8; 16], container: [u8; 16]) -> LoopMoveRequest {
    LoopMoveRequest {
        item,
        count: None,
        pickup_cell: None,
        destination: LoopDestination::Container(container),
    }
}

fn put(memory: &mut Items, item: [u8; 16], quantity: i64, place: &str) {
    memory.insert(uuid_text(item), (quantity, place.into()));
}

/// Two Characters with a backpack each on Channel 43. A route-less lane has no database.
fn run<F>(tag: &'static str, body: F) -> TestResult
where
    F: AsyncFnOnce(&Stage<'_, '_, '_>) -> TestResult + Send + 'static,
{
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    let test = move || -> TestResult {
        runtime()?.block_on(async move {
            // Node boot parses these callbacks. The first drop reads them inside its pass.
            oteryn_gameplay_quests::quest::reward_callbacks::load()?;
            let h = Harness::create(admin, tag).await?;
            seed_second_character(&h.pool).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let stage = Stage {
                h: &h,
                authority: &authority,
            };
            for who in [A, B] {
                equip_backpack(&h, &authority, who.fence()?, who.session).await?;
            }
            stage.activate(CHANNEL).await?;
            for who in [A, B] {
                stage.initialize_equipment(who).await?;
            }
            stage
                .execute("CREATE SEQUENCE channel_save_kills".into())
                .await?;
            stage
                .execute(
                    "CREATE FUNCTION channel_save_kill() RETURNS trigger \
                     LANGUAGE plpgsql SECURITY DEFINER \
                     SET search_path = pg_catalog, public, pg_temp AS $$ BEGIN \
                         PERFORM nextval('public.channel_save_kills'); \
                         PERFORM pg_terminate_backend(pg_backend_pid()); \
                         PERFORM pg_sleep(10); \
                         RETURN NULL; \
                     END $$"
                        .into(),
                )
                .await?;
            body(&stage).await?;
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || test().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "the test thread panicked")?
        .map_err(Into::into)
}

// ---- moves that are answered from memory ----

/// An id that no other row has. `round` names the move.
fn move_ids(round: u64) -> MoveIds {
    let make = |kind: u8| {
        let mut bytes = id(kind);
        bytes[..4].copy_from_slice(&[0xE0, 0, 0, 0]);
        for (byte, value) in bytes[9..15].iter_mut().zip(&round.to_be_bytes()[2..]) {
            *byte = *value;
        }
        bytes
    };
    MoveIds {
        transaction: make(1),
        event: make(2),
        fresh: make(3),
    }
}

/// Every entry of the tree with its container and place, one after the other, and everything
/// that belongs to no place. Entries of different containers may have the same ordinal and are
/// read in any order then, so the container comes first.
fn tree(inventory: &ItemUseInventory) -> TestResult<(ItemUseInventory, Vec<String>)> {
    let mut rest = inventory.clone();
    let backpack = rest.backpack.as_mut().ok_or("no backpack")?;
    let root = backpack.backpack.item_instance_id;
    let mut entries: Vec<_> = std::mem::take(&mut backpack.entries)
        .into_iter()
        .map(|entry| (root, entry))
        .chain(std::mem::take(&mut rest.nested))
        .collect();
    let orders: Vec<_> = entries
        .iter()
        .map(|(parent, entry)| (*parent, entry.placement_ordinal))
        .collect();
    entries.sort_by_key(|(parent, entry)| (*parent, std::cmp::Reverse(entry.placement_ordinal)));
    let sorted: Vec<_> = entries
        .iter()
        .map(|(parent, entry)| (*parent, entry.placement_ordinal))
        .collect();
    // Inside one container the newest entry stands first, as the player sees it.
    for parent in sorted.iter().map(|(parent, _)| parent) {
        let of = |list: &[([u8; 16], u64)]| -> Vec<u64> {
            list.iter()
                .filter(|(own, _)| own == parent)
                .map(|(_, ordinal)| *ordinal)
                .collect()
        };
        assert_eq!(of(&orders), of(&sorted), "the order of a container");
    }
    rest.keys.sort_unstable();
    let entries = entries
        .iter()
        .map(|(parent, entry)| format!("{} {entry:?}", uuid_text(*parent)))
        .collect();
    Ok((rest, entries))
}

impl Stage<'_, '_, '_> {
    async fn carried(&self, who: Who) -> TestResult<ItemUseInventory> {
        Ok(self
            .h
            .root
            .read_item_use_inventory(self.authority, &self.h.node, who.fence()?)
            .await
            .map_err(debug)?)
    }

    /// Read what `who` carries into memory, as after a login.
    async fn load(&self, journal: &ChannelJournal, who: Who) -> TestResult {
        let read = journal
            .begin_carried_read(who.save()?)
            .ok_or("something is unsaved")?;
        let stored = Arc::new(self.carried(who).await?);
        assert!(journal.keep_carried(read, stored));
        Ok(())
    }

    /// Memory shows exactly the tree that the database has: contents, amounts, places, order.
    async fn same_tree(&self, journal: &ChannelJournal, who: Who, when: &str) -> TestResult {
        let shown = journal.carried(who.save()?).ok_or("nothing is known")?;
        let stored = self.carried(who).await?;
        assert_eq!(tree(&shown)?, tree(&stored)?, "{when}");
        let findings = self.findings().await?;
        assert!(findings.is_empty(), "{when}: {findings:?}");
        Ok(())
    }

    /// The answer of the transaction to a move that memory refuses.
    async fn refused_by_the_transaction(
        &self,
        who: Who,
        command: u64,
        (request, slot): (&LoopMoveRequest, Option<u32>),
    ) -> TestResult<crate::durability::item_loop_move::LoopMoveRefusal> {
        let fence = who.fence()?;
        let command = command_of(who.session, command)?;
        let h = self.h;
        let end = soon();
        // A busy holder refuses the attempt unsent: it is repeated with a fresh permit, as a
        // parked command does.
        let answer = loop {
            let permit = SpellLanePermit::of_fresh_scope(fence.runtime_scope).await?;
            let request = request.clone();
            let answer = match slot {
                Some(slot) => {
                    h.root
                        .commit_item_loop_move_to_slot(
                            &permit,
                            self.authority,
                            &h.node,
                            &fence,
                            command,
                            &Content,
                            request,
                            slot,
                        )
                        .await
                }
                None => {
                    h.root
                        .commit_item_loop_move(
                            &permit,
                            self.authority,
                            &h.node,
                            &fence,
                            command,
                            &Content,
                            request,
                        )
                        .await
                }
            };
            match answer {
                Err(error) if error.is_holder_unavailable() && Instant::now() < end => {
                    drop(permit);
                    tokio::task::yield_now().await;
                }
                answer => break answer,
            }
        };
        match answer.map_err(debug)? {
            Err(refusal) => Ok(refusal),
            Ok(receipt) => Err(format!("the transaction accepted it: {receipt:?}").into()),
        }
    }
}

/// Decide a move from what memory shows.
fn plan_move(
    from: &ItemUseInventory,
    request: &LoopMoveRequest,
    slot: Option<u32>,
    round: u64,
) -> CarriedMove {
    plan_carried_move(from, &Content, |_| true, (request, slot), move_ids(round))
}

fn planned(moved: CarriedMove) -> TestResult<PlannedMove> {
    match moved {
        CarriedMove::Planned(planned) => Ok(*planned),
        other => Err(format!("not planned: {other:?}").into()),
    }
}

/// A small generator, so that a printed seed repeats the run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(limit.max(1)).expect("small")).expect("small")
    }

    /// Any move of an item in the tree to a place in or outside of it that exists.
    fn request(&mut self, from: &ItemUseInventory) -> TestResult<(LoopMoveRequest, Option<u32>)> {
        let backpack = from.backpack.as_ref().ok_or("no backpack")?;
        let items: Vec<_> = backpack
            .entries
            .iter()
            .chain(from.nested.iter().map(|(_, entry)| entry))
            .map(|entry| &entry.item)
            .collect();
        let item = items[self.below(items.len())];
        let destination = match self.below(4) {
            0 => LoopDestination::MainBackpack,
            1 => LoopDestination::Container(backpack.backpack.item_instance_id),
            // Bags more often than their share, and now and then something that holds nothing.
            2 => LoopDestination::Container(items[self.below(items.len())].item_instance_id),
            _ => {
                let bags: Vec<_> = items
                    .iter()
                    .filter(|item| item.definition.production_key == BAG)
                    .collect();
                LoopDestination::Container(bags[self.below(bags.len())].item_instance_id)
            }
        };
        let quantity = usize::try_from(item.quantity)?;
        let count = match self.below(3) {
            0 => Some(u32::try_from(1 + self.below(quantity))?),
            _ => None,
        };
        let slot = match self.below(3) {
            0 => Some(u32::try_from(self.below(6))?),
            _ => None,
        };
        let request = LoopMoveRequest {
            item: item.item_instance_id,
            count,
            pickup_cell: None,
            destination,
        };
        Ok((request, slot))
    }
}

/// Random moves are planned from memory and written by their queued transactions, which plan once
/// more from the stored rows and refuse a plan that differs. After each of the first ones, and
/// later after each few that share their transactions, the whole tree is the same in both. What
/// memory refuses, the transaction refuses for the same reason.
#[test]
fn random_moves_from_memory_leave_the_stored_tree() -> TestResult {
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let seed = match std::env::var("OTERYN_TEST_MOVE_SEED") {
        Ok(seed) => seed.parse()?,
        Err(_) => u64::from(clock.subsec_nanos()) | 1,
    };
    println!("OTERYN_TEST_MOVE_SEED={seed}");
    run("channel_save_random_moves", async move |stage| {
        let things = [
            (BAG, 1),
            (BAG, 1),
            (COIN, 90),
            (STONE, 1),
            (COIN, 60),
            (STONE, 1),
        ];
        for (n, (key, quantity)) in (2_u64..).zip(things) {
            stage.carry(A, n, key, quantity).await?;
        }
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[]));
        stage.load(&journal, A).await?;
        let (session, fence) = (A.save()?, A.fence()?);
        let lane = SpellLane::for_scope(scope_of(CHANNEL)?);
        let (mut dice, mut moved, mut refused) = (Dice(seed), 0, 0);
        stage
            .beside(&journal, &owner, async {
                for round in 0..120_u64 {
                    let command = 200 + round;
                    let from = journal.carried(session).ok_or("nothing is known")?;
                    let (request, slot) = dice.request(&from)?;
                    let when = format!("seed {seed}, move {round}: {request:?} to slot {slot:?}");
                    match plan_move(&from, &request, slot, round) {
                        CarriedMove::Planned(planned) => {
                            let command = command_of(A.session, command)?;
                            let (item, after) =
                                planned.into_queued(&fence, command, Arc::new(Content), &lane);
                            journal.record_item(item, &from, after).map_err(debug)?;
                            moved += 1;
                            if round >= 60 && round % 7 != 0 {
                                continue;
                            }
                        }
                        CarriedMove::Refused(refusal) => {
                            assert!(journal.items_saved(&[session], &[], soon()).await, "{when}");
                            let stored = stage
                                .refused_by_the_transaction(A, command, (&request, slot))
                                .await
                                .map_err(|error| format!("{when}: {error}"))?;
                            assert_eq!(refusal, stored, "{when}");
                            refused += 1;
                        }
                        CarriedMove::NotFromMemory => {
                            return Err(format!("{when}: not planned").into());
                        }
                    }
                    assert!(journal.items_saved(&[session], &[], soon()).await, "{when}");
                    stage.same_tree(&journal, A, &when).await?;
                }
                assert!(journal.items_saved(&[session], &[], soon()).await);
                stage.same_tree(&journal, A, "after the last move").await
            })
            .await?;
        println!("seed {seed}: {moved} moves, {refused} refused");
        assert!(moved > 0);
        assert_eq!(
            owner.count(|report| matches!(report, SaveReport::Dropped { .. })),
            0
        );
        Ok(())
    })
}

/// An action whose statements take longer than a whole group may.
#[derive(Debug)]
struct Slow(Arc<dyn QueuedItemWrite>);

impl QueuedItemWrite for Slow {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            sqlx::query("SELECT pg_sleep(0.06)")
                .execute(&mut ***tx)
                .await?;
            self.0.write(tx, context).await
        })
    }
}

/// Every member is slower than the time of a group, so each is committed by itself, and the steps
/// before the first go with it. The same when the answer of its COMMIT is lost: the stored number
/// tells how much of the save was written.
#[test]
fn a_slow_group_is_committed_in_parts() -> TestResult {
    run("channel_save_slow_group", async |stage| {
        let bag = stage.carry(A, 2, BAG, 1).await?;
        let mut stones = Vec::new();
        for n in 0..6 {
            stones.push(stage.carry(A, 3 + n, STONE, 1).await?);
        }
        let (session, fence) = (A.save()?, A.fence()?);
        for (turn, lost) in [false, true].into_iter().enumerate() {
            let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[A, B]));
            owner.quiet.set(true);
            stage.load(&journal, A).await?;
            owner.step.set(i32::try_from(turn)?);
            owner.walk(&journal);
            for (index, stone) in stones.iter().skip(turn * 3).take(3).enumerate() {
                let round = u64::try_from(turn * 3 + index)?;
                let from = journal.carried(session).ok_or("nothing is known")?;
                // The bag holds two, so the third only comes to the front of the backpack.
                let request = if index < 2 && turn == 0 {
                    into(*stone, bag)
                } else {
                    LoopMoveRequest {
                        destination: LoopDestination::MainBackpack,
                        ..into(*stone, bag)
                    }
                };
                let (item, after) = planned(plan_move(&from, &request, None, round))?.into_queued(
                    &fence,
                    command_of(A.session, 200 + round)?,
                    Arc::new(Content),
                    &SpellLane::for_scope(scope_of(CHANNEL)?),
                );
                let item = QueuedItem {
                    write: Arc::new(Slow(Arc::clone(&item.write))),
                    ..item
                };
                journal.record_item(item, &from, after).map_err(debug)?;
            }
            // The first COMMIT opens the number of the scope, the second is the first save.
            let saved = stage.beside(&journal, &owner, async {
                Ok(journal.items_saved(&[session], &[], soon()).await)
            });
            assert!(maybe_lost(lost, 1, saved).await?);
            let parts: Vec<_> = owner
                .reports
                .borrow()
                .iter()
                .filter_map(|report| match report {
                    SaveReport::Saved {
                        entries,
                        characters,
                        ..
                    } => Some((*entries, *characters)),
                    _ => None,
                })
                .collect();
            assert_eq!(parts, [(3, 2), (1, 1), (1, 1)], "lost: {lost}");
            let number: i64 = sqlx::query_scalar("SELECT batch_seq FROM game_channel_batches")
                .fetch_one(&stage.h.pool)
                .await?;
            assert_eq!(number, i64::try_from(turn + 1)?, "only the steps took one");
            assert_eq!(stage.common_step().await?, owner.step.get());
            stage.same_tree(&journal, A, "after the parts").await?;
        }
        Ok(())
    })
}

/// How long one owner of [`keep_busy`] keeps the connection.
const BUSY: Duration = Duration::from_millis(2);

/// An owner that always waits for the write connection, with a place in its queue. With a `lane`
/// it has the lane from before that wait to the end of its pass, and no place.
async fn keep_busy(
    root: &DurabilityRoot,
    lane: Option<&SpellLane>,
    served: &Cell<u32>,
) -> TestResult {
    loop {
        let permit = match lane {
            Some(lane) => Some(lane.acquire().await.map_err(|_| "an unresolved lane")?),
            None => None,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        // Whoever has the lane may not queue for the connection, and asks for it again instead.
        let place = root.holder_waiter_by(deadline);
        if lane.is_none() && place.is_none() {
            return Err("a place in the queue".into());
        }
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err("a waiting owner was never served".into());
            }
            root.wait_holder_turn(now, deadline).await;
            if let CheckoutOutcome::Acquired(pass) =
                root.checkout_semantic_pass().checkout_outcome()
            {
                pass.run(|_, _| {
                    Box::pin(async {
                        tokio::time::sleep(BUSY).await;
                        Ok(())
                    })
                })
                .await?;
                served.set(served.get() + 1);
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        drop(place);
        drop(permit);
        // The lane has other users too.
        tokio::task::yield_now().await;
    }
}

/// Eight owners wait for the only write connection without a gap, and one more has the lane most
/// of the time. A loot needs both at once, and is saved all the same, also when the saver is polled
/// as background work.
#[test]
fn loot_is_saved_behind_owners_who_always_wait_postgres() -> TestResult {
    run("channel_save_crowd", async |stage| {
        let bag = stage.carry(A, 2, BAG, 1).await?;
        let stones = [
            stage.carry(A, 3, STONE, 1).await?,
            stage.carry(A, 4, STONE, 1).await?,
        ];
        let session = A.save()?;
        let lane = SpellLane::for_scope(scope_of(CHANNEL)?);
        for (round, stone) in (0_u64..).zip(stones) {
            let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[A, B]));
            owner.quiet.set(true);
            stage.load(&journal, A).await?;
            let from = journal.carried(session).ok_or("nothing is known")?;
            let (item, after) = planned(plan_move(&from, &into(stone, bag), None, round))?
                .into_queued(
                    &A.fence()?,
                    command_of(A.session, 220 + round)?,
                    Arc::new(Content),
                    &lane,
                );
            journal
                .record_item(item.under_lane(lane.clone()), &from, after)
                .map_err(debug)?;

            let served = Cell::new(0);
            let root = &stage.h.root;
            let busy = |lane| DurabilityRoot::with_holder_owner(keep_busy(root, lane, &served));
            let save = async {
                while served.get() < 20 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                let before = served.get();
                // Far below the brake of 7 s. An unlucky host is slow, but not that slow.
                let deadline = Instant::now() + Duration::from_secs(3);
                let saver = stage.beside(&journal, &owner, async {
                    Ok(journal.items_saved(&[session], &[], deadline).await)
                });
                let saved = if round == 0 {
                    saver.await?
                } else {
                    DurabilityRoot::with_background_holder(saver).await?
                };
                TestResult::Ok((saved, served.get() > before))
            };
            let crowd = async {
                tokio::try_join!(
                    busy(None),
                    busy(None),
                    busy(None),
                    busy(None),
                    busy(None),
                    busy(None),
                    busy(None),
                    busy(None),
                    busy(Some(&lane)),
                )
            };
            let (saved, contended) = tokio::select! {
                result = save => result?,
                ended = crowd => {
                    ended?;
                    return Err("the waiting owners ended".into());
                }
            };
            assert!(saved, "round {round}: the loot is saved in time");
            assert!(contended, "round {round}: nobody else had the connection");
            // The crowd ended in the middle of a pass, and that connection is opened again.
            stage.h.root.await_ready().await?;
            stage.same_tree(&journal, A, "behind the crowd").await?;
        }
        Ok(())
    })
}

/// A group of slow actions stops at its time, and the answer of one of its COMMITs is lost, the
/// first or the second. The same save is sent again. Every id is there exactly once and no gold
/// is made or lost, with a plain batch in the save and with item actions only.
#[test]
fn a_group_without_an_answer_keeps_every_id_and_the_gold_postgres() -> TestResult {
    run("channel_save_group_lost", async |stage| {
        let gold = async || -> TestResult<i64> {
            Ok(sqlx::query_scalar(
                "SELECT COALESCE(sum(quantity), 0)::bigint FROM game_item_instances \
                  WHERE lifecycle = 1 AND definition_production_key = $1",
            )
            .bind(COIN)
            .fetch_one(&stage.h.pool)
            .await?)
        };
        let (session, fence) = (A.save()?, A.fence()?);
        let lane = SpellLane::for_scope(scope_of(CHANNEL)?);
        // The full stack comes first and takes nothing from the second.
        let hoard = stage.carry(A, 2, COIN, 100).await?;
        let purse = stage.carry(A, 3, COIN, 90).await?;
        let mut things = Vec::new();
        for n in 0..4 {
            let bag = stage.carry(A, 4 + 2 * n, BAG, 1).await?;
            things.push((bag, stage.carry(A, 5 + 2 * n, STONE, 1).await?));
        }
        let turns = [(true, 1), (true, 2), (false, 1), (false, 2)];
        for ((turn, (batch, skip)), (bag, stone)) in (0_u64..).zip(turns).zip(things) {
            let when = format!("a batch: {batch}, after {skip} COMMITs");
            let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[A, B]));
            owner.quiet.set(true);
            stage.load(&journal, A).await?;
            let (gold_before, mut ids) = (gold().await?, stage.ids().await?);
            if batch {
                owner.step.set(i32::try_from(turn)?);
                owner.walk(&journal);
            }
            let part = |item, count| LoopMoveRequest {
                count: Some(count),
                ..into(item, bag)
            };
            let requests = [
                part(purse, 10),
                into(stone, bag),
                LoopMoveRequest {
                    destination: LoopDestination::MainBackpack,
                    ..part(hoard, 10)
                },
            ];
            for (round, request) in (turn * 3..).zip(&requests) {
                let from = journal.carried(session).ok_or("nothing is known")?;
                let (item, after) = planned(plan_move(&from, request, None, round))?.into_queued(
                    &fence,
                    command_of(A.session, 240 + round)?,
                    Arc::new(Content),
                    &lane,
                );
                if request.count.is_some() {
                    ids.push(uuid_text(move_ids(round).fresh));
                }
                let item = QueuedItem {
                    write: Arc::new(Slow(Arc::clone(&item.write))),
                    ..item
                };
                journal.record_item(item, &from, after).map_err(debug)?;
            }
            let saved = stage.beside(&journal, &owner, async {
                Ok(journal.items_saved(&[session], &[], soon()).await)
            });
            assert!(maybe_lost(true, skip, saved).await?, "{when}");
            stage.h.root.await_ready().await?;

            let parts: Vec<_> = owner
                .reports
                .borrow()
                .iter()
                .filter_map(|report| match report {
                    SaveReport::Saved { entries, .. } => Some(*entries),
                    _ => None,
                })
                .collect();
            assert!(parts.len() > 1, "{when}: one COMMIT for {parts:?}");
            assert_eq!(
                parts.iter().sum::<usize>(),
                if batch { 5 } else { 3 },
                "{when}"
            );
            assert_eq!(
                owner.count(|report| matches!(report, SaveReport::Dropped { .. })),
                0,
                "{when}"
            );
            ids.sort_unstable();
            assert_eq!(stage.ids().await?, ids, "{when}");
            assert_eq!(gold().await?, gold_before, "{when}");
            stage.same_tree(&journal, A, &when).await?;
        }
        Ok(())
    })
}

// ---- drops that are answered from memory ----

/// `who` drops `count` of `item`, planned from what memory shows now. The id on the Ground.
fn drop_now(
    journal: &ChannelJournal,
    who: Who,
    (item, count): ([u8; 16], Option<u32>),
    round: u64,
) -> TestResult<[u8; 16]> {
    let from = journal.carried(who.save()?).ok_or("nothing is known")?;
    let request = LoopMoveRequest {
        count,
        ..drop_on_ground(item)
    };
    let (entry, after) = planned(plan_move(&from, &request, None, round))?.into_queued(
        &who.fence()?,
        command_of(who.session, 300 + round)?,
        Arc::new(Content),
        &SpellLane::for_scope(scope_of(CHANNEL)?),
    );
    let lying = entry.ground.as_ref().ok_or("it is no drop")?;
    let lying = lying.item.item_instance_id;
    journal.record_item(entry, &from, after).map_err(debug)?;
    Ok(lying)
}

/// A drops a stone and a part of a stack, and the server dies before the first save, between the
/// two, or after both. Whatever is saved is a beginning of what A did, and every id is in one
/// place. Then B picks the stone up. The same when the answer of a COMMIT is lost.
#[test]
fn a_drop_from_memory_is_saved_or_never_was_postgres() -> TestResult {
    run("channel_save_drop", async |stage| {
        let session = A.save()?;
        let coins = stage.carry(A, 2, COIN, 90).await?;
        let stones = [
            (stage.carry(A, 3, STONE, 1).await?, false, 50),
            (stage.carry(A, 4, STONE, 1).await?, true, 10),
        ];
        for (turn, (stone, lost, left)) in (0_u64..).zip(stones) {
            let mut memory = stage.stored().await?;
            let owner = Owner::new(&[]);

            let journal = journal_of(CHANNEL, RARELY)?;
            stage.load(&journal, A).await?;
            assert_eq!(drop_now(&journal, A, (stone, None), 10 * turn)?, stone);
            drop_now(&journal, A, (coins, Some(40)), 10 * turn + 1)?;
            assert_eq!(journal.unsaved_drops().len(), 2);
            stage.same(&memory, "nothing was saved").await?;

            let journal = journal_of(CHANNEL, RARELY)?;
            stage.load(&journal, A).await?;
            drop_now(&journal, A, (stone, None), 10 * turn + 2)?;
            let saved = stage.beside(&journal, &owner, async {
                let saved = journal.items_saved(&[session], &[], soon()).await;
                drop_now(&journal, A, (coins, Some(40)), 10 * turn + 3)?;
                Ok(saved)
            });
            assert!(maybe_lost(lost, 1, saved).await?);
            stage.h.root.await_ready().await?;
            put(&mut memory, stone, 1, "ground");
            stage.same(&memory, "the first was saved").await?;

            let journal = journal_of(CHANNEL, RARELY)?;
            stage.load(&journal, A).await?;
            let part = drop_now(&journal, A, (coins, Some(40)), 10 * turn + 4)?;
            assert!(
                stage
                    .beside(&journal, &owner, async {
                        Ok(journal.drops_saved(|cell| cell == CELL, soon()).await)
                    })
                    .await?
            );
            assert!(journal.unsaved_drops().is_empty());
            put(&mut memory, coins, left, &A.place());
            put(&mut memory, part, 40, "ground");
            stage.same(&memory, "both are saved").await?;
            stage.same_tree(&journal, A, "both are saved").await?;

            let pick = Action::Move(B, 100 + turn, pick_up(stone));
            stage.send(&pick, false).await?;
            put(&mut memory, stone, 1, &B.place());
            stage.same(&memory, "B has the stone").await?;
        }
        Ok(())
    })
}

/// Something else already moved the first item of A. That drop is refused, the next one of A was
/// planned after it and goes too, and the drop of B is saved.
#[test]
fn a_refused_drop_takes_only_what_depends_on_it_postgres() -> TestResult {
    run("channel_save_drop_refused", async |stage| {
        let [gone, kept] = [
            stage.carry(A, 2, STONE, 1).await?,
            stage.carry(A, 3, STONE, 1).await?,
        ];
        let other = stage.carry(B, 4, STONE, 1).await?;
        let mut memory = stage.stored().await?;
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[]));
        stage.load(&journal, A).await?;
        stage.load(&journal, B).await?;
        stage
            .send(&Action::Move(A, 100, drop_on_ground(gone)), false)
            .await?;
        put(&mut memory, gone, 1, "ground");

        drop_now(&journal, A, (gone, None), 0)?;
        drop_now(&journal, A, (kept, None), 1)?;
        drop_now(&journal, B, (other, None), 2)?;
        stage
            .beside(&journal, &owner, async {
                journal.save_early();
                until("the list is empty", async || {
                    Ok(journal.unsaved_drops().is_empty())
                })
                .await
            })
            .await?;
        put(&mut memory, other, 1, "ground");
        stage.same(&memory, "after the refusal").await?;
        assert_eq!(journal.drops_lost(), 2);
        assert!(journal.ending(A.save()?).is_some());
        assert_eq!(journal.ending(B.save()?), None);
        Ok(())
    })
}

// ---- uses, loot and moves that are answered from memory, before an action that commits first ----

/// `who` drinks one of `stack`, planned from what memory shows now. The id of the flask stack.
fn drink_now(
    journal: &ChannelJournal,
    who: Who,
    stack: [u8; 16],
    round: u64,
) -> TestResult<[u8; 16]> {
    let from = journal.carried(who.save()?).ok_or("nothing is known")?;
    let entries = &from.backpack.as_ref().ok_or("no backpack")?.entries;
    let potion = entries
        .iter()
        .map(|entry| &entry.item)
        .find(|item| item.item_instance_id == stack)
        .ok_or("no potion is left")?;
    let ids = move_ids(round);
    let flasks = entries
        .iter()
        .map(|entry| &entry.item)
        .find(|item| item.definition.production_key == FLASK);
    let highest = entries.iter().map(|entry| entry.placement_ordinal).max();
    let flask = match flasks {
        Some(flasks) => ItemUseFlaskPlan::Stack {
            item_instance_id: flasks.item_instance_id,
            definition: flasks.definition.clone(),
            quantity_before: flasks.quantity,
        },
        None => ItemUseFlaskPlan::New {
            item_instance_id: ids.fresh,
            definition: typed("Item", FLASK, "definition-r1"),
            placement_ordinal: highest.ok_or("an empty backpack")? + 1,
        },
    };
    let request = ItemUseRequest {
        kind: ItemUseKind::Potion,
        command_id: 400 + round,
        content_revision: from.content_revision.clone(),
        ruleset_revision: from.ruleset_revision.clone(),
        sim_revision: "sim-1".into(),
        transaction_id: ids.transaction,
        event_id: ids.event,
        occurred_at_unix_ms: 1_800_000_000_000,
        server_build_id: "channel-save-test".into(),
        source_item_instance_id: stack,
        source_definition: potion.definition.clone(),
        source_quantity_before: potion.quantity,
        flask,
    };
    let queued = QueuedUse::new(request, false, false).ok_or("not a use from memory")?;
    let after = queued.after(&from).ok_or("the plan does not fit")?;
    let touches = queued.touches();
    let flask = *touches.last().ok_or("no flask")?;
    let entry = QueuedItem::new(ids.transaction, &who.fence()?, touches, Arc::new(queued));
    journal.record_item(entry, &from, after).map_err(debug)?;
    Ok(flask)
}

/// Ten potions of one stack without a wait. The process dies when five are saved, so the other
/// five were never drunk. The next one drinks them while the answer of a COMMIT is lost. Every
/// potion is one transaction, and one flask stack has all of the flasks.
#[test]
fn ten_potions_in_a_row_are_saved_one_by_one_postgres() -> TestResult {
    run("channel_save_potions", async |stage| {
        let session = A.save()?;
        // Its definition decides nothing here: a use names its stack and the flask.
        let stack = stage.carry(A, 2, COIN, 10).await?;
        let owner = Owner::new(&[]);

        let journal = journal_of(CHANNEL, RARELY)?;
        stage.load(&journal, A).await?;
        let mut memory = stage.stored().await?;
        let flasks = drink_now(&journal, A, stack, 0)?;
        for round in 1..5 {
            assert_eq!(drink_now(&journal, A, stack, round)?, flasks);
        }
        stage.same(&memory, "nothing was saved").await?;
        let saved = stage.beside(&journal, &owner, async {
            let saved = journal.items_saved(&[session], &[], soon()).await;
            for round in 5..10 {
                drink_now(&journal, A, stack, round)?;
            }
            Ok(saved)
        });
        assert!(saved.await?);
        put(&mut memory, stack, 5, &A.place());
        put(&mut memory, flasks, 5, &A.place());
        stage.same(&memory, "five are saved").await?;

        let journal = journal_of(CHANNEL, RARELY)?;
        stage.load(&journal, A).await?;
        for round in 10..15 {
            assert_eq!(drink_now(&journal, A, stack, round)?, flasks);
        }
        let saved = stage.beside(&journal, &owner, async {
            Ok(journal.items_saved(&[session], &[], soon()).await)
        });
        assert!(maybe_lost(true, 1, saved).await?);
        stage.h.root.await_ready().await?;
        memory.remove(&uuid_text(stack));
        put(&mut memory, flasks, 10, &A.place());
        stage.same(&memory, "all ten are saved").await?;
        stage.same_tree(&journal, A, "all ten are saved").await?;
        let (uses, transactions): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(DISTINCT created_xact_id) FROM game_item_use_records",
        )
        .fetch_one(&stage.h.pool)
        .await?;
        assert_eq!((uses, transactions), (10, 10));
        Ok(())
    })
}

impl Stage<'_, '_, '_> {
    /// Read what `who` carries and the most that it may weigh, as the first loot does.
    async fn load_with_limit(&self, journal: &ChannelJournal, who: Who) -> TestResult {
        let read = journal
            .begin_carried_read(who.save()?)
            .ok_or("something is unsaved")?;
        let stored = self.carried(who).await?;
        let capacity = self
            .h
            .root
            .read_inventory_capacity(
                self.authority,
                &self.h.node,
                who.fence()?,
                None,
                &LastingCapacity(&TEST_WEIGHTS),
            )
            .await
            .map_err(debug)?
            .ok_or("no capacity")?;
        let limit = carried_limit(&stored, capacity, &TEST_WEIGHTS).ok_or("no limit")?;
        assert!(journal.keep_carried_up_to(read, Arc::new(stored), Some(limit)));
        Ok(())
    }

    /// Both players and one corpse in the memory of a new process.
    async fn beside_corpse(&self, corpse: [u8; 16]) -> TestResult<ChannelJournal> {
        let journal = journal_of(CHANNEL, RARELY)?;
        for who in [A, B] {
            self.load_with_limit(&journal, who).await?;
        }
        let read = journal.begin_corpse_read(corpse).ok_or("loot is unsaved")?;
        let stored = self
            .h
            .root
            .read_corpse_copy(self.authority, scope_of(CHANNEL)?, corpse)
            .await
            .map_err(debug)?
            .ok_or("no corpse")?;
        let free = Instant::now() + stored.exclusive;
        assert!(journal.keep_corpse(read, Arc::new(stored.copy), free));
        Ok(journal)
    }
}

/// `who` takes `item` out of `corpse`. `false` when memory cannot say yes.
fn loot_now(
    journal: &ChannelJournal,
    who: Who,
    (corpse, item): ([u8; 16], [u8; 16]),
    round: u64,
) -> TestResult<bool> {
    let session = who.save()?;
    let (carried, limit) = journal
        .carried_with_limit(session)
        .ok_or("nothing is known")?;
    let held = journal.corpse(corpse).ok_or("the corpse is not known")?;
    let ids = move_ids(round);
    let planned = plan_corpse_loot(
        (&carried, &held),
        take(who.session, 500 + round, item)?,
        LootFacts {
            character: session.character,
            free: journal.corpse_is_free(corpse),
            limit,
        },
        &TEST_WEIGHTS,
        LootIds {
            transaction: ids.transaction,
            event: ids.event,
        },
    );
    let CorpseLoot::Planned(planned) = planned else {
        return Ok(false);
    };
    let lane = SpellLane::for_scope(scope_of(CHANNEL)?);
    let (entry, after, left) = planned.into_queued(&who.fence()?, lane, Arc::new(TEST_WEIGHTS));
    journal
        .record_loot(entry, (&carried, &held), (after, left))
        .map_err(debug)?;
    Ok(true)
}

/// A and B loot one corpse. Of two who want one item, one gets it. Loot that was not saved is in
/// the corpse after a crash, and saved loot is with its player although the answer of its COMMIT
/// was lost. Then A loots once more and dies at once: the loot is saved first, and the death
/// takes it to the Ground.
#[test]
fn loot_from_memory_has_one_owner_and_a_death_takes_it_postgres() -> TestResult {
    run("channel_save_loot", async |stage| {
        let (h, authority) = (stage.h, stage.authority);
        let corpse = mint_corpse(h, authority, 1_000, id(A.character)).await?;
        let first = put_loot(h, corpse, 1_000, 1, 100).await?;
        let second = put_loot(h, corpse, 1_000, 2, 104).await?;
        let third = put_loot(h, corpse, 1_000, 3, 108).await?;
        set_materialized_ago(h, corpse, 60_000).await?;
        let mut memory = stage.stored().await?;
        let owner = Owner::new(&[]);

        let journal = stage.beside_corpse(corpse).await?;
        assert!(loot_now(&journal, A, (corpse, first), 0)?);
        assert!(!loot_now(&journal, B, (corpse, first), 1)?, "it is gone");
        assert!(loot_now(&journal, B, (corpse, second), 2)?);
        stage.same(&memory, "nothing was saved").await?;

        let journal = stage.beside_corpse(corpse).await?;
        assert!(loot_now(&journal, A, (corpse, first), 3)?);
        assert!(loot_now(&journal, B, (corpse, second), 4)?);
        let sessions = [A.save()?, B.save()?];
        let saved = stage.beside(&journal, &owner, async {
            Ok(journal.items_saved(&sessions, &[], soon()).await)
        });
        assert!(maybe_lost(true, 1, saved).await?);
        h.root.await_ready().await?;
        put(&mut memory, first, 1, &A.place());
        put(&mut memory, second, 1, &B.place());
        stage.same(&memory, "both are saved").await?;
        for who in [A, B] {
            stage.same_tree(&journal, who, "both are saved").await?;
        }

        // The next process: the saver of the last one is gone.
        let journal = stage.beside_corpse(corpse).await?;
        assert!(loot_now(&journal, A, (corpse, third), 5)?);
        let saved = stage.beside(&journal, &owner, async {
            let ready = journal.commit_first(&[A.save()?], soon()).await;
            let _dying = ready.map_err(debug)?;
            put(&mut memory, third, 1, &A.place());
            stage.same(&memory, "saved before the death").await?;
            let fence = A.fence()?;
            let gameplay = CurrentCharacterGameplayFence {
                character_id: fence.character_id,
                game_session_id: fence.game_session_id,
                connection_generation: fence.connection_generation,
                character_lease_generation: fence.character_lease_generation,
                runtime_scope: fence.runtime_scope,
                scope_ownership_generation: fence.scope_ownership_generation,
                expected_character_revision: CharacterRevision::new(
                    h.character_revision().await?.parse()?,
                )
                .map_err(debug)?,
            };
            let died = death()?;
            let death_occurrence = *died.occurrence.as_bytes();
            h.root
                .commit_character_death(authority, &h.node, gameplay, died)
                .await
                .map_err(debug)?;
            let permit = SpellLanePermit::of_fresh_scope(fence.runtime_scope).await?;
            for (item_instance, seed) in [(first, 180), (third, 182)] {
                let cause = PlayerDeathDropCause {
                    death_occurrence,
                    item_instance,
                };
                h.root
                    .commit_player_death_drop(
                        &permit,
                        authority,
                        &h.node,
                        fence,
                        cause,
                        death_item(seed),
                    )
                    .await
                    .map_err(debug)?;
            }
            Ok(())
        });
        saved.await?;
        for item in [first, third] {
            put(&mut memory, item, 1, "ground");
        }
        stage.same(&memory, "after the death").await
    })
}

/// One UUIDv7 that this process has not made before.
fn new_id() -> Option<[u8; 16]> {
    static MADE: AtomicU32 = AtomicU32::new(1);
    let mut bytes = id(9);
    bytes[..4].copy_from_slice(&[0xE1, 0, 0, 0]);
    bytes[9..13].copy_from_slice(&MADE.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    Some(bytes)
}

fn cause_of(actor: u32, purpose: &str, draw: u32) -> TestResult<ItemMintCause> {
    Ok(ItemMintCause::for_test(
        WorldId::decode(&id(WORLD)).map_err(debug)?,
        ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        ScopeOwnershipGeneration::new(1).map_err(debug)?,
        actor,
        1,
        typed("LootTable", "fixture:loot.alpha", "loot-r1"),
        purpose.into(),
        draw,
    ))
}

/// The body of monster `actor`.
fn body_of(actor: u32) -> TestResult<ItemMintRequest> {
    Ok(ItemMintRequest {
        cause: cause_of(actor, CORPSE_MATERIALIZATION_PURPOSE_KEY, 0)?,
        item: typed("ItemType", "fixture:corpse.rat", "corpse-r1"),
        quantity: 1,
        ground: GroundPlacement {
            spatial_position: vec![0, 0, 0, 9, 0, 0, 0, 9, 0, 0],
            corpse_ref: id(3).to_vec(),
            map_revision: "map-1".into(),
            content_revision: "content-1".into(),
            native_room_placement_context: id(6).to_vec(),
        },
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    })
}

impl Stage<'_, '_, '_> {
    /// `who` kills monster `actor`. Memory has its corpse with two items, and nothing is stored.
    async fn kill(
        &self,
        journal: &ChannelJournal,
        who: Who,
        actor: u32,
    ) -> TestResult<([u8; 16], [[u8; 16]; 2])> {
        let (fence, body) = (who.fence()?, body_of(actor)?);
        let (root, node) = (&self.h.root, &self.h.node);
        let read = root
            .read_kill_corpse_room(self.authority, node, fence.character_id, &body)
            .await
            .map_err(debug)?;
        let room = read
            .room
            .filter(|room| room.fits(UnsavedRoots::default()))
            .ok_or("no room")?;
        let mut planned =
            PlannedKillCorpse::new(body, fence.character_id, room, new_id).map_err(debug)?;
        let corpse = planned.corpse().item_instance_id;
        let mut loot = [[0; 16]; 2];
        for (item, ordinal) in loot.iter_mut().zip(1..) {
            *item = planned
                .add(CorpseLootMintRequest {
                    cause: cause_of(actor, "fixture:purpose.drop", ordinal)?,
                    item: loot_facts().definition,
                    quantity: 1,
                    placement: CorpseContainerPlacement {
                        corpse_item_instance_id: corpse,
                        placement_ordinal: ordinal,
                        fluid_subtype: None,
                    },
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                })
                .map_err(debug)?;
        }
        let entry = planned
            .into_queued(&fence, SpellLane::for_scope(scope_of(CHANNEL)?))
            .map_err(debug)?;
        journal.record_kill_corpse(entry).map_err(debug)?;
        Ok((corpse, loot))
    }
}

/// A kills a monster and loots it before anything is saved. When the server ends then, there never
/// was a corpse. When A leaves instead, corpse and loot are saved first, each once, although the
/// answer of a COMMIT is lost. Then the stored corpse is as any other one: B loots what is left.
#[test]
fn a_kill_from_memory_is_minted_once_or_never_was_postgres() -> TestResult {
    run("channel_save_kill", async |stage| {
        let (h, owner) = (stage.h, Owner::new(&[]));
        let mut memory = stage.stored().await?;

        let journal = journal_of(CHANNEL, RARELY)?;
        stage.load_with_limit(&journal, A).await?;
        let (corpse, [first, _]) = stage.kill(&journal, A, 1_000).await?;
        assert!(loot_now(&journal, A, (corpse, first), 0)?);
        stage.same(&memory, "nothing was saved").await?;

        // The next process, and the same monster once more. Each round loses another COMMIT.
        let mut last = None;
        for (lost, actor) in [(0, 1_000_u32), (1, 1_001)] {
            let journal = journal_of(CHANNEL, RARELY)?;
            for who in [A, B] {
                stage.load_with_limit(&journal, who).await?;
            }
            let (corpse, [first, second]) = stage.kill(&journal, A, actor).await?;
            let round = u64::from(actor);
            assert!(loot_now(&journal, A, (corpse, first), round)?);
            assert!(
                !loot_now(&journal, B, (corpse, second), round + 100)?,
                "the time of A is not over"
            );
            let left = stage.beside(&journal, &owner, async {
                let left = journal.leave(A.save()?, soon()).await.map_err(debug)?;
                left.released(A.save()?);
                Ok(())
            });
            maybe_lost(true, lost, left).await?;
            h.root.await_ready().await?;
            put(&mut memory, corpse, 1, "ground");
            put(&mut memory, first, 1, &A.place());
            put(&mut memory, second, 1, "corpse");
            stage.same(&memory, "corpse and loot are saved").await?;
            let again = h
                .root
                .read_kill_corpse_room(
                    stage.authority,
                    &h.node,
                    A.fence()?.character_id,
                    &body_of(actor)?,
                )
                .await
                .map_err(debug)?;
            assert!(again.room.is_none(), "this death has its corpse");
            last = Some((corpse, second));
        }
        assert_eq!(
            owner.count(|report| matches!(report, SaveReport::Dropped { .. })),
            0
        );

        let (corpse, second) = last.ok_or("no kill")?;
        set_materialized_ago(h, corpse, 60_000).await?;
        let journal = stage.beside_corpse(corpse).await?;
        assert!(loot_now(&journal, B, (corpse, second), 2_000)?);
        let saved = stage.beside(&journal, &owner, async {
            Ok(journal.items_saved(&[B.save()?], &[], soon()).await)
        });
        assert!(saved.await?);
        put(&mut memory, second, 1, &B.place());
        stage.same(&memory, "after B").await
    })
}

/// `who` picks the unsaved drop `item` up again, or the drop of somebody else.
fn pick_up_now(journal: &ChannelJournal, who: Who, item: [u8; 16], round: u64) -> TestResult {
    let (from, limit) = journal
        .carried_with_limit(who.save()?)
        .ok_or("nothing is known")?;
    let drop = journal
        .unsaved_drops()
        .into_iter()
        .find(|drop| drop.item.item_instance_id == item)
        .ok_or("nothing lies there")?;
    let (entry, after) = planned(plan_dropped_pickup(
        (&from, limit),
        &drop,
        &Content,
        |_| true,
        (&pick_up(item), None),
        move_ids(round),
    ))?
    .into_queued(
        &who.fence()?,
        command_of(who.session, 300 + round)?,
        Arc::new(Content),
        &SpellLane::for_scope(scope_of(CHANNEL)?),
    );
    journal.record_item(entry, &from, after).map_err(debug)?;
    Ok(())
}

/// A new corpse, loot of A and B out of an old one, a drop of each, a pickup and the steps of both
/// are one round. The answer of the COMMIT of its group is lost, and every item is once where
/// memory has it. The pickup changes the item of a drop, so it is saved behind it.
#[test]
fn a_mixed_group_on_the_ground_is_saved_as_a_whole_postgres() -> TestResult {
    run("channel_save_lane_group", async |stage| {
        let (h, authority) = (stage.h, stage.authority);
        let old = mint_corpse(h, authority, 1_000, id(A.character)).await?;
        let first = put_loot(h, old, 1_000, 1, 100).await?;
        let second = put_loot(h, old, 1_000, 2, 104).await?;
        set_materialized_ago(h, old, 60_000).await?;
        let stones = [
            stage.carry(A, 2, STONE, 1).await?,
            stage.carry(B, 3, STONE, 1).await?,
        ];
        let mut memory = stage.stored().await?;
        let owner = Owner::new(&[A, B]);
        owner.quiet.set(true);

        let journal = stage.beside_corpse(old).await?;
        owner.walk(&journal);
        let (corpse, loot) = stage.kill(&journal, A, 1_001).await?;
        assert!(loot_now(&journal, B, (old, first), 0)?);
        assert!(loot_now(&journal, A, (old, second), 1)?);
        drop_now(&journal, A, (stones[0], None), 2)?;
        drop_now(&journal, B, (stones[1], None), 3)?;
        pick_up_now(&journal, B, stones[0], 4)?;
        stage.same(&memory, "nothing was saved").await?;

        let sessions = [A.save()?, B.save()?];
        // Time enough for all of them, however slow this computer is.
        let root = root_with(
            stage,
            WriteSettings {
                group: GroupLimits {
                    time: MAX_GROUP_TIME,
                    ..GroupLimits::default()
                },
                ..WriteSettings::default()
            },
        )
        .await?;
        // The authority of one root is refused by another.
        let seal = stage.h.recovery.seal_current().map_err(debug)?;
        let own = root.open_character_authority(&seal).await.map_err(debug)?;
        let saver = Stage {
            h: stage.h,
            authority: &own,
        };
        let saved = saver.beside_on(&root, &journal, &owner, async {
            Ok(journal.items_saved(&sessions, &[], soon()).await)
        });
        assert!(maybe_lost(true, 1, saved).await?);
        root.close_test_pools().await;
        let figures = journal.take_figures().ok_or("the list is on")?;
        assert_eq!((figures.produced, figures.saved), (8, 8));
        assert_eq!(figures.groups, 2, "the pickup is the second one");
        put(&mut memory, corpse, 1, "ground");
        for item in loot {
            put(&mut memory, item, 1, "corpse");
        }
        put(&mut memory, first, 1, &B.place());
        put(&mut memory, second, 1, &A.place());
        put(&mut memory, stones[0], 1, &B.place());
        put(&mut memory, stones[1], 1, "ground");
        stage.same(&memory, "the round is saved").await?;
        for who in [A, B] {
            stage.same_tree(&journal, who, "the round is saved").await?;
        }
        assert_eq!(stage.common_step().await?, owner.step.get());
        assert_eq!(
            owner.count(|report| matches!(report, SaveReport::Dropped { .. })),
            0
        );
        Ok(())
    })
}

/// The corpse of this death is stored already when the one from memory is saved. The second one is
/// refused with what A took out of it, and A plays on after a new login. B loses nothing.
#[test]
fn a_refused_corpse_is_not_minted_and_takes_its_loot_along_postgres() -> TestResult {
    run("channel_save_kill_refused", async |stage| {
        let bag = stage.carry(B, 2, BAG, 1).await?;
        let stone = stage.carry(B, 3, STONE, 1).await?;
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[]));
        stage.load_with_limit(&journal, A).await?;
        stage.load(&journal, B).await?;
        let (corpse, [first, _]) = stage.kill(&journal, A, 1_000).await?;
        assert!(loot_now(&journal, A, (corpse, first), 0)?);
        move_now(&journal, B, &into(stone, bag), 1)?;
        mint_corpse(stage.h, stage.authority, 1_000, id(A.character)).await?;
        let memory = stage.stored().await?;
        let (a, b) = (A.save()?, B.save()?);
        stage
            .beside(&journal, &owner, async {
                assert!(journal.items_saved(&[b], &[], soon()).await);
                until("the refusal", async || Ok(journal.ending(a).is_some())).await
            })
            .await?;
        assert_eq!(journal.ending(b), None);
        assert!(journal.corpse(corpse).is_none());
        assert!(journal.unsaved_corpses().is_empty());
        stage.same_tree(&journal, B, "B plays on").await?;
        stage.same(&memory, "one corpse, and no loot").await
    })
}

/// `who` moves an item inside the backpack tree, planned from what memory shows now.
fn move_now(
    journal: &ChannelJournal,
    who: Who,
    request: &LoopMoveRequest,
    round: u64,
) -> TestResult {
    let from = journal.carried(who.save()?).ok_or("nothing is known")?;
    let (item, after) = planned(plan_move(&from, request, None, round))?.into_queued(
        &who.fence()?,
        command_of(who.session, 200 + round)?,
        Arc::new(Content),
        &SpellLane::for_scope(scope_of(CHANNEL)?),
    );
    journal.record_item(item, &from, after).map_err(debug)?;
    Ok(())
}

/// A logs in again while a move is unsaved, and the connection of its COMMIT breaks before the
/// database has it. The list finds that nothing was written and saves the move again, once. Only
/// then the old session ends, and the new one goes on from the moved item.
#[test]
fn a_login_waits_for_an_unsaved_move_and_its_lost_commit_postgres() -> TestResult {
    run("channel_save_move_login", async |stage| {
        let bag = stage.carry(A, 2, BAG, 1).await?;
        let stones = [
            stage.carry(A, 3, STONE, 1).await?,
            stage.carry(A, 4, STONE, 1).await?,
        ];
        let memory = stage.stored().await?;
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[]));
        stage.load(&journal, A).await?;
        let lose = Arc::new(AtomicBool::new(false));
        let next = Who {
            session: 52,
            lease: 2,
            ..A
        };
        with_commit_transport_loss(
            Arc::clone(&lose),
            stage.beside(&journal, &owner, async {
                move_now(&journal, A, &into(stones[0], bag), 0)?;
                assert!(journal.items_saved(&[A.save()?], &[], soon()).await);
                move_now(&journal, A, &into(stones[1], bag), 1)?;
                lose.store(true, Ordering::Release);
                let left = journal.leave(A.save()?, soon()).await.map_err(debug)?;
                assert!(!lose.load(Ordering::Acquire), "no COMMIT was lost");
                stage
                    .same_tree(&journal, A, "saved before the login")
                    .await?;
                stage.swap(A, next).await?;
                left.released(A.save()?);
                assert!(journal.carried(A.save()?).is_none());

                stage.load(&journal, next).await?;
                let out = LoopMoveRequest {
                    destination: LoopDestination::MainBackpack,
                    ..into(stones[1], bag)
                };
                move_now(&journal, next, &out, 2)?;
                assert!(journal.items_saved(&[next.save()?], &[], soon()).await);
                stage.same_tree(&journal, next, "after the login").await
            }),
        )
        .await?;
        assert!(owner.count(|report| matches!(report, SaveReport::Again { .. })) > 0);
        assert_eq!(stage.h.count("game_item_loop_move_receipts").await?, 3);
        stage.same(&memory, "after the login").await
    })
}

/// A picks a stone up that B dropped, puts it into a bag and takes it out again from memory, and
/// trades it at once. The trade finds both moves saved.
#[test]
fn a_trade_waits_for_the_moves_after_a_pickup_postgres() -> TestResult {
    run("channel_save_trade_after_pickup", async |stage| {
        let bag = stage.carry(A, 2, BAG, 1).await?;
        let stone = stage.carry(B, 2, STONE, 1).await?;
        let theirs = stage.carry(B, 3, STONE, 1).await?;
        let mut memory = stage.stored().await?;
        for action in [
            Action::Move(B, 100, drop_on_ground(stone)),
            Action::Move(A, 100, pick_up(stone)),
        ] {
            stage.send(&action, false).await?;
        }
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[]));
        stage.load(&journal, A).await?;
        let out = LoopMoveRequest {
            destination: LoopDestination::MainBackpack,
            ..into(stone, bag)
        };
        for (round, request) in (0..).zip([into(stone, bag), out]) {
            move_now(&journal, A, &request, round)?;
        }
        let trade = stage.beside(&journal, &owner, async {
            let ready = journal
                .commit_first(&[A.save()?, B.save()?], soon())
                .await
                .map_err(debug)?;
            stage
                .same_tree(&journal, A, "saved before the trade")
                .await?;
            let trade = stage.trade(0, [stone, theirs]).await?;
            assert!(
                stage.send(&trade, true).await.is_err(),
                "the answer of its COMMIT is lost"
            );
            drop(ready);
            Ok(())
        });
        trade.await?;
        stage.h.root.await_ready().await?;
        assert_eq!(
            owner.count(|report| matches!(report, SaveReport::Dropped { .. })),
            0
        );
        assert_eq!(journal.ending(A.save()?), None);
        put(&mut memory, stone, 1, &B.place());
        put(&mut memory, theirs, 1, &A.place());
        stage.same(&memory, "after the trade").await
    })
}

// ---- crashes of the saver ----

/// The database ends the save at its number, between the rows of A and B, and at its COMMIT.
/// Each time both Characters are back at one earlier step, every item is where it was, and the
/// next process goes on from there.
#[test]
fn a_crash_anywhere_in_a_save_keeps_every_item_once() -> TestResult {
    run("channel_save_crash", async |stage| {
        let between = format!(
            "TRIGGER channel_save_kill BEFORE INSERT OR UPDATE ON game_character_last_positions \
             FOR EACH ROW WHEN (NEW.character_id = '{}')",
            B.place()
        );
        let points = [
            (
                "game_channel_batches",
                "TRIGGER channel_save_kill BEFORE UPDATE ON game_channel_batches \
                 FOR EACH ROW WHEN (NEW.batch_seq > OLD.batch_seq)",
            ),
            ("game_character_last_positions", between.as_str()),
            (
                "game_channel_batches",
                "CONSTRAINT TRIGGER channel_save_kill AFTER UPDATE ON game_channel_batches \
                 DEFERRABLE INITIALLY DEFERRED \
                 FOR EACH ROW WHEN (NEW.batch_seq > OLD.batch_seq)",
            ),
        ];
        let mut stones = Vec::new();
        for n in 0..3 {
            stones.push(stage.carry(A, 2 + n, STONE, 1).await?);
        }
        let mut memory = stage.stored().await?;
        let owner = Owner::new(&[A, B]);
        for (round, point) in points.iter().enumerate() {
            let killed = stage.kills().await?;
            let command = 100 + u64::try_from(round)?;
            let stone = stones[round];
            let journal = journal_of(CHANNEL, OFTEN)?;
            let kept = stage
                .beside(&journal, &owner, async {
                    let action = Action::Move(A, command, drop_on_ground(stone));
                    stage.act(&journal, &owner, &action, false).await?;
                    stage.saved_up_to(owner.step.get()).await?;
                    let kept = stage.common_step().await?;
                    stage.arm(&[*point]).await?;
                    // Play goes on while the saves fail.
                    until("the crash", async || Ok(stage.kills().await? > killed)).await?;
                    Ok(kept)
                })
                .await?;
            stage.disarm(&[*point]).await?;
            put(&mut memory, stone, 1, "ground");
            let when = format!("after a crash at {}", point.1);
            stage.same(&memory, &when).await?;
            let after = stage.common_step().await?;
            assert!(kept <= after && after <= owner.step.get(), "{when}");

            let journal = journal_of(CHANNEL, OFTEN)?;
            stage
                .beside(&journal, &owner, async {
                    stage.saved_up_to(owner.step.get() + 1).await
                })
                .await?;
            stage.same(&memory, "after the restart").await?;
        }
        Ok(())
    })
}

/// The process dies with unsaved play. The steps since the last save are gone for both
/// Characters, and the hand-off before it stands for both.
#[test]
fn a_crash_between_two_saves_loses_steps_and_no_item() -> TestResult {
    run("channel_save_between", async |stage| {
        let stone = stage.carry(A, 2, STONE, 1).await?;
        let mut memory = stage.stored().await?;
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[A, B]));
        let saved = stage
            .beside(&journal, &owner, async {
                for action in [
                    Action::Move(A, 100, drop_on_ground(stone)),
                    Action::Move(B, 100, pick_up(stone)),
                ] {
                    stage.act(&journal, &owner, &action, false).await?;
                }
                let saved = owner.step.get();
                for _ in 0..5 {
                    owner.walk(&journal);
                }
                Ok(saved)
            })
            .await?;
        stage.h.root.await_ready().await?;
        put(&mut memory, stone, 1, &B.place());
        stage.same(&memory, "after the crash").await?;
        assert_eq!(stage.common_step().await?, saved);
        Ok(())
    })
}

/// The database ends every save for some seconds and then works again, under one saver. Play goes
/// on, then brakes: nobody new may enter. Afterwards every move and step is written once, nothing
/// was given up, and the brake is off.
#[test]
fn a_short_outage_delays_the_play_and_loses_nothing() -> TestResult {
    run("channel_save_outage", async |stage| {
        let bag = stage.carry(A, 2, BAG, 1).await?;
        let stones = [
            stage.carry(A, 3, STONE, 1).await?,
            stage.carry(A, 4, STONE, 1).await?,
        ];
        let memory = stage.stored().await?;
        // Also a save that ends early, after one item action and before any place, takes no number.
        let outage = [
            (
                "game_channel_batches",
                "TRIGGER channel_save_kill BEFORE UPDATE ON game_channel_batches \
                 FOR EACH ROW WHEN (NEW.batch_seq > OLD.batch_seq)",
            ),
            (
                "game_item_loop_move_receipts",
                "TRIGGER channel_save_kill BEFORE INSERT ON game_item_loop_move_receipts \
                 FOR EACH ROW",
            ),
        ];
        let journal = ChannelJournal::new(
            true,
            scope_of(CHANNEL)?,
            ScopeOwnershipGeneration::new(1).map_err(debug)?,
            None,
            Timing {
                save: OFTEN,
                brake: Duration::from_secs(3),
                hold: Duration::from_secs(40),
                ..Timing::default()
            },
        );
        let owner = Owner::new(&[A, B]);
        stage.load(&journal, A).await?;
        let end = stage
            .to_the_end(&journal, &owner, async {
                stage.saved_up_to(1).await?;
                stage.arm(&outage).await?;
                move_now(&journal, A, &into(stones[0], bag), 0)?;
                until("a failed save", async || Ok(stage.kills().await? > 0)).await?;
                let kept = stage.common_step().await?;
                move_now(&journal, A, &into(stones[1], bag), 1)?;
                until("the brake", async || Ok(journal.play() == Play::Brake)).await?;
                assert!(!journal.accepts_sessions());
                // The root of the saver connects again by itself.
                until("a repeated save", async || Ok(stage.kills().await? > 1)).await?;
                assert_eq!(stage.common_step().await?, kept);
                assert_eq!(stage.h.count("game_item_loop_move_receipts").await?, 0);

                stage.disarm(&outage).await?;
                assert!(journal.items_saved(&[A.save()?], &[], soon()).await);
                stage.saved_up_to(owner.step.get() + 1).await?;
                until("the end of the brake", async || {
                    Ok(journal.play() == Play::Normal)
                })
                .await?;
                assert!(journal.accepts_sessions());
                Ok(())
            })
            .await?;
        assert_eq!(end, RunEnd::Saved);
        assert_eq!(
            owner.count(|report| {
                !matches!(report, SaveReport::Saved { .. } | SaveReport::Again { .. })
            }),
            0,
            "play was given up"
        );
        assert_eq!(stage.common_step().await?, owner.step.get());
        assert_eq!(stage.h.count("game_item_loop_move_receipts").await?, 2);
        stage
            .same_tree(&journal, A, "after the short outage")
            .await?;
        stage.same(&memory, "after the short outage").await
    })
}

/// The answer of a COMMIT is lost, once with the save rolled back and once with it written. The
/// saver finds out by the number: every save counts once and nothing is dropped.
#[test]
fn an_unknown_commit_of_a_save_is_settled_and_no_item_moves() -> TestResult {
    run("channel_save_unknown", async |stage| {
        stage.carry(A, 2, STONE, 1).await?;
        stage.carry(B, 2, COIN, 7).await?;
        let memory = stage.stored().await?;
        let owner = Owner::new(&[A, B]);
        let settled = async |owner: &Owner| -> TestResult {
            let number: i64 = sqlx::query_scalar("SELECT batch_seq FROM game_channel_batches")
                .fetch_one(&stage.h.pool)
                .await?;
            let saves = owner.count(|report| matches!(report, SaveReport::Saved { .. }));
            assert_eq!(
                number,
                i64::try_from(saves)?,
                "a save counted twice or never"
            );
            assert!(
                owner.count(|report| matches!(report, SaveReport::Again { .. })) > 0,
                "no answer was missing"
            );
            assert_eq!(
                owner.count(|report| {
                    !matches!(report, SaveReport::Saved { .. } | SaveReport::Again { .. })
                }),
                0
            );
            assert_eq!(stage.common_step().await?, owner.step.get());
            stage.same(&memory, "after the unknown COMMIT").await
        };

        let lose = Arc::new(AtomicBool::new(false));
        let journal = journal_of(CHANNEL, OFTEN)?;
        let end = with_commit_transport_loss(
            Arc::clone(&lose),
            stage.to_the_end(&journal, &owner, async {
                stage.saved_up_to(1).await?;
                lose.store(true, Ordering::Release);
                until(
                    "the lost COMMIT",
                    async || Ok(!lose.load(Ordering::Acquire)),
                )
                .await?;
                stage.saved_up_to(owner.step.get() + 1).await
            }),
        )
        .await?;
        assert_eq!(end, RunEnd::Saved);
        settled(&owner).await?;

        // The first COMMIT of a process opens the number. The second is a save.
        let repeats = owner.count(|report| matches!(report, SaveReport::Again { .. }));
        let journal = journal_of(CHANNEL, OFTEN)?;
        let from = owner.step.get();
        let (end, reached) = with_single_stalled_commit_response(
            1,
            stage.to_the_end(&journal, &owner, async {
                until("the late answer", async || {
                    Ok(owner.count(|report| matches!(report, SaveReport::Again { .. })) > repeats)
                })
                .await?;
                stage.saved_up_to(from + 2).await
            }),
        )
        .await;
        assert!(reached);
        assert_eq!(end?, RunEnd::Saved);
        settled(&owner).await
    })
}

/// A planned stop writes the last step of everybody.
#[test]
fn a_clean_shutdown_saves_everything() -> TestResult {
    run("channel_save_stop", async |stage| {
        let stone = stage.carry(A, 2, STONE, 1).await?;
        let mut memory = stage.stored().await?;
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[A, B]));
        let end = stage
            .to_the_end(&journal, &owner, async {
                let action = Action::Move(A, 100, drop_on_ground(stone));
                stage.act(&journal, &owner, &action, false).await?;
                for _ in 0..3 {
                    owner.walk(&journal);
                }
                Ok(())
            })
            .await?;
        assert_eq!(end, RunEnd::Saved);
        put(&mut memory, stone, 1, "ground");
        stage.same(&memory, "after the stop").await?;
        assert_eq!(stage.common_step().await?, owner.step.get());
        Ok(())
    })
}

// ---- sessions and Channels ----

/// A logs in again while a save hangs in the database: the old session ends only after its play
/// is saved, and writes nothing afterwards. B is taken over without a word: only the unsaved
/// steps of B are gone. No item is touched by either.
#[test]
fn a_relogin_during_a_save_keeps_every_item_once() -> TestResult {
    run("channel_save_relogin", async |stage| {
        stage.carry(A, 2, STONE, 1).await?;
        stage.carry(B, 2, COIN, 7).await?;
        let memory = stage.stored().await?;
        let (journal, owner) = (journal_of(CHANNEL, OFTEN)?, Owner::new(&[A, B]));
        let (a2, b2) = (
            Who {
                session: 52,
                lease: 2,
                ..A
            },
            Who {
                session: 53,
                lease: 2,
                ..B
            },
        );
        stage
            .beside(&journal, &owner, async {
                stage.saved_up_to(1).await?;
                let mut blocker = stage.h.pool.begin().await?;
                sqlx::query("LOCK TABLE game_character_last_positions IN SHARE MODE")
                    .execute(&mut *blocker)
                    .await?;
                owner.walk(&journal);
                let last = owner.step.get();
                let early = journal
                    .leave(A.save()?, Instant::now() + Duration::from_millis(300))
                    .await;
                assert_eq!(early.err(), Some(NotReady::TryAgain));
                blocker.rollback().await?;
                let left = journal.leave(A.save()?, soon()).await.map_err(debug)?;
                assert!(stage.step(A).await? >= last);
                stage.swap(A, a2).await?;
                left.released(A.save()?);
                assert_eq!(
                    record(&journal, A, owner.step.get() + 100),
                    Err(NotRecorded::Ended)
                );
                owner.who.borrow_mut()[0] = a2;
                stage.each_saved_up_to(owner.step.get() + 1).await?;
                stage.same(&memory, "after the login of A").await?;

                owner.quiet.set(true);
                // Nothing waits any more when two looks 200 ms apart see the same step.
                until("a quiet list", async || {
                    let step = stage.common_step().await?;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    Ok(stage.common_step().await? == step && step == owner.step.get())
                })
                .await?;
                let kept = stage.step(B).await?;
                stage.swap(B, b2).await?;
                owner.walk(&journal);
                let last = owner.step.get();
                let lost = CharacterId::from_bytes(id(B.character)).map_err(debug)?;
                until("the end of the old session", async || {
                    Ok(owner.count(|report| {
                        matches!(report, SaveReport::Dropped { characters, reason, .. }
                            if characters == &[lost] && *reason == SaveRefusalReason::SessionEnded)
                    }) == 1)
                })
                .await?;
                until("the step of A", async || Ok(stage.step(A).await? == last)).await?;
                assert_eq!(stage.step(B).await?, kept);
                owner.who.borrow_mut()[1] = b2;
                owner.quiet.set(false);
                stage.each_saved_up_to(last + 1).await
            })
            .await?;
        stage.same(&memory, "after the login of B").await
    })
}

/// A leaves for another Channel with its items, B stays. Two lists save beside each other, A
/// moves an item over there, and the process dies.
#[test]
fn a_channel_change_carries_every_item_once() -> TestResult {
    run("channel_save_change", async |stage| {
        let bag = stage.carry(A, 2, BAG, 1).await?;
        let stone = stage.carry(A, 3, STONE, 1).await?;
        stage.carry(B, 2, COIN, 7).await?;
        stage.own_other_channel().await?;
        let memory = stage.stored().await?;
        let moved = Who {
            session: 52,
            lease: 2,
            channel: OTHER_CHANNEL,
            ..A
        };
        let (here, owner) = (journal_of(CHANNEL, OFTEN)?, Owner::new(&[A, B]));
        let (there, arrivals) = (journal_of(OTHER_CHANNEL, OFTEN)?, Owner::new(&[]));
        stage
            .beside(&here, &owner, async {
                stage.saved_up_to(1).await?;
                owner.walk(&here);
                let last = owner.step.get();
                let left = here.leave(A.save()?, soon()).await.map_err(debug)?;
                assert!(stage.step(A).await? >= last, "the last step came along");
                stage.swap(A, moved).await?;
                left.released(A.save()?);
                owner.who.borrow_mut().retain(|who| *who != A);
                stage.same(&memory, "after the change").await?;

                arrivals.step.set(owner.step.get());
                arrivals.who.borrow_mut().push(moved);
                stage
                    .beside(&there, &arrivals, async {
                        let from = arrivals.step.get();
                        until(
                            "a save over there",
                            async || Ok(stage.step(A).await? > from),
                        )
                        .await?;
                        // The stone goes into the bag. No save of the first Channel may run then.
                        owner.quiet.set(true);
                        let drained = here.commit_first(&owner.sessions()?, soon()).await;
                        drop(drained.map_err(debug)?);
                        let action = Action::Move(moved, 100, into(stone, bag));
                        stage.act(&there, &arrivals, &action, false).await?;
                        owner.quiet.set(false);
                        let (a, b) = (stage.step(A).await?, stage.step(B).await?);
                        until("both Channels", async || {
                            Ok(stage.step(A).await? > a && stage.step(B).await? > b)
                        })
                        .await
                    })
                    .await
            })
            .await?;
        stage.h.root.await_ready().await?;
        stage.same(&memory, "after the crash").await?;
        assert_eq!(
            owner.count(|report| matches!(report, SaveReport::Dropped { .. })),
            0
        );
        Ok(())
    })
}

// ---- hand-offs ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// The database dies between the rows of the two holders.
    Middle,
    /// It dies while it carries out the COMMIT.
    Commit,
    /// The COMMIT is done and its answer never comes.
    Answer,
}

/// Send `action` with `fault` and let the process die with it. Either both sides have it or
/// neither. Then a new process sends the same action again, and it counts once.
async fn hand_off(
    stage: &Stage<'_, '_, '_>,
    owner: &Owner,
    memory: &mut Items,
    (action, fault): (&Action, Fault),
    effect: &[([u8; 16], String)],
) -> TestResult {
    let points: &[(&str, &str)] = match fault {
        Fault::Middle => &[(
            "game_item_container_entries",
            "TRIGGER channel_save_kill AFTER INSERT OR UPDATE OR DELETE \
             ON game_item_container_entries FOR EACH ROW",
        )],
        Fault::Commit => &[
            (
                "game_item_loop_move_receipts",
                "CONSTRAINT TRIGGER channel_save_kill AFTER INSERT ON game_item_loop_move_receipts \
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW",
            ),
            (
                "game_item_transfer_receipts",
                "CONSTRAINT TRIGGER channel_save_kill AFTER INSERT ON game_item_transfer_receipts \
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW",
            ),
            (
                "game_player_trade_receipts",
                "CONSTRAINT TRIGGER channel_save_kill AFTER INSERT ON game_player_trade_receipts \
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW",
            ),
        ],
        Fault::Answer => &[],
    };
    let mut after = memory.clone();
    for (item, place) in effect {
        put(&mut after, *item, 1, place);
    }
    assert_ne!(*memory, after, "the action hands something over");
    let killed = stage.kills().await?;
    stage.arm(points).await?;
    let journal = journal_of(CHANNEL, OFTEN)?;
    let mut walked = 0;
    let sent = stage
        .beside(&journal, owner, async {
            let sent = stage
                .act(&journal, owner, action, fault == Fault::Answer)
                .await;
            walked = owner.step.get();
            Ok(sent.is_ok())
        })
        .await?;
    stage.disarm(points).await?;
    let when = format!("{fault:?}");
    if fault == Fault::Answer {
        stage.same(&after, &when).await?;
    } else {
        assert!(!sent, "{when}");
        assert_eq!(stage.kills().await?, killed + 1, "{when}");
        stage.same(memory, &when).await?;
    }
    assert_eq!(
        stage.common_step().await?,
        walked,
        "the play before the action was saved first"
    );

    let journal = journal_of(CHANNEL, OFTEN)?;
    stage
        .beside(&journal, owner, stage.act(&journal, owner, action, false))
        .await?;
    stage.h.root.await_ready().await?;
    stage.same(&after, "after it was sent again").await?;
    *memory = after;
    Ok(())
}

const FAULTS: [Fault; 3] = [Fault::Middle, Fault::Commit, Fault::Answer];

/// A drops, B picks up.
#[test]
fn a_drop_and_a_pickup_reach_both_players_or_neither() -> TestResult {
    run("channel_save_ground", async |stage| {
        let mut stones = Vec::new();
        for n in 0..3 {
            stones.push(stage.carry(A, 2 + n, STONE, 1).await?);
        }
        let mut memory = stage.stored().await?;
        let owner = Owner::new(&[A, B]);
        for ((fault, stone), command) in FAULTS.into_iter().zip(stones).zip(100..) {
            let drop = Action::Move(A, command, drop_on_ground(stone));
            let effect = [(stone, "ground".into())];
            hand_off(stage, &owner, &mut memory, (&drop, fault), &effect).await?;
            let pick = Action::Move(B, command, pick_up(stone));
            let effect = [(stone, B.place())];
            hand_off(stage, &owner, &mut memory, (&pick, fault), &effect).await?;
        }
        Ok(())
    })
}

/// B takes loot out of a corpse that A made. The window of A is over.
#[test]
fn corpse_loot_reaches_the_player_or_stays() -> TestResult {
    run("channel_save_corpse", async |stage| {
        let corpse = mint_corpse(stage.h, stage.authority, 1_000, id(A.character)).await?;
        let mut loot = Vec::new();
        for (ordinal, seed) in [(1, 100), (2, 104), (3, 108)] {
            loot.push(put_loot(stage.h, corpse, 1_000, ordinal, seed).await?);
        }
        set_materialized_ago(stage.h, corpse, 60_000).await?;
        let mut memory = stage.stored().await?;
        let owner = Owner::new(&[A, B]);
        for ((fault, item), command) in FAULTS.into_iter().zip(loot).zip(100..) {
            let take = Action::Take(B, command, item);
            let effect = [(item, B.place())];
            hand_off(stage, &owner, &mut memory, (&take, fault), &effect).await?;
        }
        Ok(())
    })
}

/// A and B trade a stone each.
#[test]
fn a_trade_reaches_both_players_or_neither() -> TestResult {
    run("channel_save_trade", async |stage| {
        let mut stones = Vec::new();
        for n in 0..3 {
            stones.push([
                stage.carry(A, 2 + n, STONE, 1).await?,
                stage.carry(B, 2 + n, STONE, 1).await?,
            ]);
        }
        let mut memory = stage.stored().await?;
        let owner = Owner::new(&[A, B]);
        for ((fault, [ours, theirs]), round) in FAULTS.into_iter().zip(stones).zip(0..) {
            let trade = stage.trade(round, [ours, theirs]).await?;
            let effect = [(ours, B.place()), (theirs, A.place())];
            hand_off(stage, &owner, &mut memory, (&trade, fault), &effect).await?;
        }
        Ok(())
    })
}

// ---- stacks ----

/// Which id lives on when stacks split and merge, and that no coin is made or lost: a split gives
/// the part that leaves a new id, a merge keeps the id of the stack that receives, and the stack
/// that ran empty is retired and in no place.
#[test]
fn splits_and_merges_keep_the_total_and_say_which_id_lives_on() -> TestResult {
    run("channel_save_stacks", async |stage| {
        let first = stage.carry(A, 2, COIN, 50).await?;
        let bag = stage.carry(A, 3, BAG, 1).await?;
        let purse = stage.carry(B, 2, COIN, 7).await?;
        let mut memory = stage.stored().await?;
        let (journal, owner) = (journal_of(CHANNEL, OFTEN)?, Owner::new(&[A, B]));
        // The one id that the database has and memory does not.
        let new_id = async |memory: &Items| -> TestResult<String> {
            let stored = stage.stored().await?;
            let mut new = stored.keys().filter(|item| !memory.contains_key(*item));
            match (new.next(), new.next()) {
                (Some(item), None) => Ok(item.clone()),
                other => Err(format!("expected one new id, got {other:?}").into()),
            }
        };
        stage
            .beside(&journal, &owner, async {
                // Split 20 off: the source keeps its id, the part gets a new one.
                let split = LoopMoveRequest {
                    count: Some(20),
                    ..into(first, bag)
                };
                let action = Action::Move(A, 100, split);
                stage.act(&journal, &owner, &action, false).await?;
                let second = new_id(&memory).await?;
                put(&mut memory, first, 30, &A.place());
                memory.insert(second.clone(), (20, A.place()));
                stage.same(&memory, "after the split").await?;

                // The rest follows: the stack in the bag receives it and the source is retired.
                let action = Action::Move(A, 101, into(first, bag));
                stage.act(&journal, &owner, &action, false).await?;
                memory.remove(&uuid_text(first));
                memory.insert(second.clone(), (50, A.place()));
                stage.same(&memory, "after the merge").await?;
                assert_eq!(stage.h.item_state(first).await?, (0, 2));

                // 15 of them on the Ground: a new id again.
                let drop = LoopMoveRequest {
                    count: Some(15),
                    ..drop_on_ground(bytes_of(&second)?)
                };
                let action = Action::Move(A, 102, drop);
                stage.act(&journal, &owner, &action, false).await?;
                let third = new_id(&memory).await?;
                memory.insert(second.clone(), (35, A.place()));
                memory.insert(third.clone(), (15, "ground".into()));
                stage.same(&memory, "after the drop").await?;

                // B picks them up: the purse receives them, the Ground stack is retired.
                let action = Action::Move(B, 100, pick_up(bytes_of(&third)?));
                stage.act(&journal, &owner, &action, false).await?;
                memory.remove(&third);
                put(&mut memory, purse, 22, &B.place());
                stage.same(&memory, "after the pickup").await?;
                assert_eq!(stage.h.item_state(bytes_of(&third)?).await?, (0, 2));
                Ok(())
            })
            .await?;
        stage.h.root.await_ready().await?;
        stage.same(&memory, "after the crash").await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT sum(quantity)::bigint FROM game_item_instances \
              WHERE definition_production_key = $1",
        )
        .bind(COIN)
        .fetch_one(&stage.h.pool)
        .await?;
        assert_eq!(total, 57);
        Ok(())
    })
}

fn bytes_of(item: &str) -> TestResult<[u8; 16]> {
    let hex = item.replace('-', "");
    let mut bytes = [0; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * index..2 * index + 2).ok_or("short id")?, 16)?;
    }
    Ok(bytes)
}

// ---- the check itself ----

/// The check finds what it is for: an id in two places, one in none, a used up one that is still
/// somewhere, and a container inside its own content.
#[test]
fn the_custody_check_names_every_broken_item() -> TestResult {
    run("channel_save_check", async |stage| {
        let bag = stage.carry(A, 2, BAG, 1).await?;
        let inner = stage.carry(A, 3, BAG, 1).await?;
        let coin = stage.carry(A, 4, COIN, 50).await?;
        let (twice, nowhere) = (
            stage.carry(A, 5, STONE, 1).await?,
            stage.carry(A, 6, STONE, 1).await?,
        );
        assert!(stage.findings().await?.is_empty());
        let [bag, inner, coin, twice, nowhere] = [bag, inner, coin, twice, nowhere].map(uuid_text);
        for (item, parent) in [(&bag, &inner), (&inner, &bag)] {
            stage
                .h
                .tamper(&format!(
                    "INSERT INTO game_item_nested_entries \
                       (item_instance_id, world_id, parent_item_instance_id, placement_ordinal, \
                        placed_transaction_id) \
                     SELECT item_instance_id, world_id, '{parent}', 1, placed_transaction_id \
                       FROM game_item_container_entries WHERE item_instance_id = '{item}'"
                ))
                .await?;
        }
        for statement in [
            format!(
                "DELETE FROM game_item_container_entries \
                  WHERE item_instance_id IN ('{bag}','{inner}','{nowhere}')"
            ),
            format!(
                "INSERT INTO game_item_character_inbox_locations \
                   (item_instance_id, world_id, character_id, ordinal) \
                 SELECT item_instance_id, world_id, '{}', 1 \
                   FROM game_item_container_entries WHERE item_instance_id = '{twice}'",
                B.place()
            ),
            format!(
                "UPDATE game_item_instances SET lifecycle = 2, quantity = 0 \
                  WHERE item_instance_id = '{coin}'"
            ),
        ] {
            stage.h.tamper(&statement).await?;
        }
        let mut expected = [
            (bag, "NO_OWNER"),
            (inner, "NO_OWNER"),
            (coin, "RETIRED_LOCATED"),
            (twice, "DUPLICATE"),
            (nowhere, "NO_LOCATION"),
        ]
        .map(|(item, finding)| (item, finding.to_owned()));
        expected.sort();
        assert_eq!(stage.findings().await?, expected);
        Ok(())
    })
}

/// A root of its own on the database of `stage`, with several write connections.
async fn wide_root(stage: &Stage<'_, '_, '_>) -> TestResult<DurabilityRoot> {
    let writes = WriteSettings {
        connections: 4,
        member_lock: true,
        ..WriteSettings::default()
    };
    root_with(stage, writes).await
}

async fn root_with(stage: &Stage<'_, '_, '_>, writes: WriteSettings) -> TestResult<DurabilityRoot> {
    let root =
        DurabilityRoot::connect_test_runtime(&stage.h.database.url)?.with_test_writes(writes)?;
    root.await_ready().await?;
    Ok(root)
}

/// Another writer has the row of `item` until the answer is dropped.
async fn hold_item(
    stage: &Stage<'_, '_, '_>,
    item: [u8; 16],
) -> TestResult<sqlx::Transaction<'static, sqlx::Postgres>> {
    let mut held = stage.h.pool.begin().await?;
    sqlx::query("SELECT 1 FROM game_item_instances WHERE item_instance_id = $1::uuid FOR UPDATE")
        .bind(uuid_text(item))
        .execute(&mut *held)
        .await?;
    Ok(held)
}

/// The save of A waits for a row that somebody else has. B shares nothing with it and is saved on
/// another connection meanwhile.
#[test]
fn two_independent_saves_run_on_two_connections_postgres() -> TestResult {
    run("channel_save_streams", async |stage| {
        let dropped = stage.carry(A, 2, STONE, 1).await?;
        let bag = stage.carry(B, 3, BAG, 1).await?;
        let moved = stage.carry(B, 4, STONE, 1).await?;
        let mut memory = stage.stored().await?;
        let (journal, owner) = (journal_of(CHANNEL, RARELY)?, Owner::new(&[]));
        for who in [A, B] {
            stage.load(&journal, who).await?;
        }
        let root = wide_root(stage).await?;
        // The authority of one root is refused by another.
        let seal = stage.h.recovery.seal_current().map_err(debug)?;
        let own = root.open_character_authority(&seal).await.map_err(debug)?;
        let saver = Stage {
            h: stage.h,
            authority: &own,
        };
        let (a, b) = (A.save()?, B.save()?);
        let held = hold_item(stage, dropped).await?;
        saver
            .beside_on(&root, &journal, &owner, async {
                drop_now(&journal, A, (dropped, None), 0)?;
                move_now(&journal, B, &into(moved, bag), 1)?;
                assert!(journal.items_saved(&[b], &[], soon()).await);
                assert!(!journal.owes_items(b.game_session));
                assert!(journal.owes_items(a.game_session), "A still waits");
                held.rollback().await?;
                assert!(journal.items_saved(&[a], &[], soon()).await);
                Ok(())
            })
            .await?;
        put(&mut memory, dropped, 1, "ground");
        stage.same(&memory, "both are saved").await?;
        stage.same_tree(&journal, B, "both are saved").await?;
        root.close_test_pools().await;
        Ok(())
    })
}

/// Both loot one corpse. The save of A is on its way and waits. That of B is not sent past it,
/// although other connections are free, and follows when A is saved.
#[test]
fn two_saves_of_one_corpse_keep_their_order_postgres() -> TestResult {
    run("channel_save_corpse_order", async |stage| {
        let h = stage.h;
        let corpse = mint_corpse(h, stage.authority, 1_000, id(A.character)).await?;
        let first = put_loot(h, corpse, 1_000, 1, 100).await?;
        let second = put_loot(h, corpse, 1_000, 2, 104).await?;
        set_materialized_ago(h, corpse, 60_000).await?;
        let mut memory = stage.stored().await?;
        let journal = stage.beside_corpse(corpse).await?;
        let owner = Owner::new(&[]);
        let root = wide_root(stage).await?;
        // The authority of one root is refused by another.
        let seal = stage.h.recovery.seal_current().map_err(debug)?;
        let own = root.open_character_authority(&seal).await.map_err(debug)?;
        let saver = Stage {
            h: stage.h,
            authority: &own,
        };
        let (a, b) = (A.save()?, B.save()?);
        let held = hold_item(stage, first).await?;
        saver
            .beside_on(&root, &journal, &owner, async {
                assert!(loot_now(&journal, A, (corpse, first), 0)?);
                journal.save_early();
                tokio::time::sleep(Duration::from_millis(200)).await;
                assert!(loot_now(&journal, B, (corpse, second), 1)?);
                journal.save_early();
                tokio::time::sleep(Duration::from_millis(400)).await;
                assert!(journal.owes_items(a.game_session));
                assert!(journal.owes_items(b.game_session), "B waits behind A");
                stage.same(&memory, "nothing is saved").await?;
                held.rollback().await?;
                assert!(journal.items_saved(&[a, b], &[], soon()).await);
                Ok(())
            })
            .await?;
        put(&mut memory, first, 1, &A.place());
        put(&mut memory, second, 1, &B.place());
        stage.same(&memory, "both are saved").await?;
        root.close_test_pools().await;
        Ok(())
    })
}
