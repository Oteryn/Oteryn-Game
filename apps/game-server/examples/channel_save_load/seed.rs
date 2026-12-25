//! The synthetic world: its Characters, their sessions and what they carry. Rows that only a login
//! or an operator writes come from SQL. Every item is minted and carried by the real writers.
use super::{Outcome, text};
use oteryn_game_server::character_recovery_fence::CharacterRecoveryStore;
use oteryn_game_server::domain::CharacterId;
use oteryn_game_server::durability::DurabilityRoot;
use oteryn_game_server::durability::admission_authority_guards::GuardPublicationDisposition;
use oteryn_game_server::durability::channel_batch::{ExperiencePoint, SaveSession};
use oteryn_game_server::durability::character_authority::ReconciledCharacterAuthority;
use oteryn_game_server::durability::character_equipment::{
    assert_equipment_authority_in_transaction, initialize_equipment_in_transaction,
};
use oteryn_game_server::durability::item_loop_move::ItemLoopContent;
use oteryn_game_server::durability::item_mint::{
    GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
};
use oteryn_game_server::durability::item_transfer::{
    CurrentCharacterItemFence, ItemDefinitionFacts, ItemStackClass, ItemTransferDestination,
    ItemTransferOutcome, ItemTransferRequest, ItemWeightLookup, ItemWeightRefused,
};
use oteryn_game_server::durability::item_weight_lookup::TEST_WEIGHTS;
use oteryn_game_server::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, BootstrapSecret, ControlActor,
    LaunchBinding, NodeIncarnationProof, OperationKey, RuntimeScopeAssignmentWriter,
};
use oteryn_game_server::durability::spell_owner_commit::SpellLanePermit;
use oteryn_game_server::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
    AdmissionAuthorityOwningPublisherV1, AdmissionAuthorityPublicationChangeV1,
    AdmissionAuthorityPublicationErrorV1, AdmissionAuthorityPublicationV1,
    AdmissionPublicationPreconditionV1, AdmissionPublicationPurposeV1,
    AdmissionPublicationSourceV1,
};
use oteryn_game_server::foundation::{
    ChannelId, CommandId, CommandRef, ConnectionGeneration, GameSessionId, NodeId,
    RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
};
use sqlx::Connection;
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

pub const STONE: &str = "fixture:b3.stone";
const BACKPACK: &str = "fixture:b3.backpack";
const BAG: &str = "fixture:b3.bag";
/// It stacks to 100 and is used up one by one, as a rune is.
const RUNE: &str = "fixture:b3.coin";
pub const RUNES: u32 = 100;
pub const CONTENT: &str = "content-1";
pub const RULESET: &str = "ruleset-1";
pub const SIMULATION: &str = "sim-1";
pub const MAP: &str = "map-1";
const DIGEST: [u8; 32] = [1; 32];
const CHANNELS: u32 = 2;
/// The directory of the recovery fence in the one of this run.
const FENCE: &str = "fence";

// ---- identities ----

/// One id for each kind and number. All of them are UUIDv7 in form.
fn id(kind: u8, number: u32) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[0] = kind;
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes[9..13].copy_from_slice(&number.to_be_bytes());
    bytes
}

/// An id that nothing in this run has yet.
pub fn new_id() -> Option<[u8; 16]> {
    static MADE: AtomicU32 = AtomicU32::new(0);
    Some(id(0xE0, MADE.fetch_add(1, Ordering::Relaxed)))
}

/// A monster that nobody killed yet.
pub fn new_actor() -> u32 {
    static MADE: AtomicU32 = AtomicU32::new(1);
    MADE.fetch_add(1, Ordering::Relaxed)
}

const ACCOUNT: u8 = 1;
const CHARACTER: u8 = 2;
const OPERATION: u8 = 3;
const EVENT: u8 = 4;
const TRANSACTION: u8 = 5;
const DECISION: u8 = 6;
const SESSION: u8 = 7;
const WORLD: [u8; 16] = [8, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
const CHANNEL: u8 = 9;
const NODE: u8 = 10;
const RECOVERY: u8 = 11;
/// Where all of the ground is, as the placement of an item names it.
pub const PLACE: [u8; 16] = [12, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];

pub fn cell(x: u32, y: u32, floor: u16) -> Vec<u8> {
    let mut cell = x.to_be_bytes().to_vec();
    cell.extend_from_slice(&y.to_be_bytes());
    cell.extend_from_slice(&floor.to_be_bytes());
    cell
}

pub fn definition(family: &str, key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: family.into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    }
}

// ---- content ----

/// A backpack of 20, bags of 2, runes that stack to 100 and plain stones. Everything weighs 1.
pub struct Content;

impl ItemWeightLookup for Content {
    fn generation_digest(&self) -> [u8; 32] {
        TEST_WEIGHTS.generation_digest()
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        self.loop_facts(definition)
            .map(|_| 1)
            .ok_or(ItemWeightRefused::Unknown)
    }
}

impl ItemLoopContent for Content {
    fn loop_content_digest(&self) -> [u8; 32] {
        DIGEST
    }

    fn loop_facts(&self, found: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        let capacity = match found.production_key.as_str() {
            BACKPACK => Some(20),
            BAG => Some(2),
            RUNE | STONE => None,
            _ => return None,
        };
        (*found == definition("Item", &found.production_key)).then(|| ItemDefinitionFacts {
            container_capacity: capacity,
            container_slot_equip_pattern: capacity.is_some(),
            ..plain(&found.production_key)
        })
    }
}

/// An item as the transfer of a whole entry names it.
fn plain(key: &str) -> ItemDefinitionFacts {
    ItemDefinitionFacts {
        weight: Some(1),
        definition: definition("Item", key),
        stack: if key == RUNE {
            ItemStackClass::Stackable {
                proven_maximum: Some(RUNES),
            }
        } else {
            ItemStackClass::NonStackable
        },
        container_capacity: None,
        container_slot_equip_pattern: false,
    }
}

fn backpack() -> ItemDefinitionFacts {
    ItemDefinitionFacts {
        container_capacity: Some(20),
        container_slot_equip_pattern: true,
        ..plain(BACKPACK)
    }
}

/// One entry of `key` into the main backpack, from the Ground or out of a corpse.
pub fn to_backpack(command: CommandRef, item: [u8; 16], key: &str) -> ItemTransferRequest {
    ItemTransferRequest {
        weight_generation_digest: TEST_WEIGHTS.generation_digest(),
        command,
        source_item_instance_id: item,
        destination: ItemTransferDestination::MainBackpack,
        item: plain(key),
        backpack: Some(backpack()),
        content_revision: CONTENT.into(),
        ruleset_revision: RULESET.into(),
        sim_revision: SIMULATION.into(),
    }
}

// ---- who plays ----

/// One Character with its session, and what this process keeps of it.
pub struct Player {
    pub session: SaveSession,
    pub fence: CurrentCharacterItemFence,
    pub bag: [u8; 16],
    pub rune: [u8; 16],
    /// The first goes in and out of the bag, the second to the Ground and back.
    pub stones: [[u8; 16]; 2],
    pub experience: Cell<ExperiencePoint>,
    pub step: Cell<u8>,
    command: Cell<u64>,
}

impl Player {
    fn new(number: u32, channel: u32) -> Outcome<Self> {
        let character = CharacterId::from_bytes(id(CHARACTER, number)).map_err(text)?;
        let game_session = GameSessionId::decode(&id(SESSION, number)).map_err(text)?;
        Ok(Self {
            session: SaveSession {
                character,
                game_session,
                lease_generation: 1,
            },
            fence: CurrentCharacterItemFence {
                character_id: character,
                game_session_id: game_session,
                connection_generation: ConnectionGeneration::new(1).map_err(text)?,
                character_lease_generation: 1,
                runtime_scope: scope(channel)?,
                scope_ownership_generation: generation()?,
            },
            bag: [0; 16],
            rune: [0; 16],
            stones: [[0; 16]; 2],
            experience: Cell::new(ExperiencePoint {
                level: 9,
                total: 6_500,
            }),
            // Not all of them do the same at the same time.
            step: Cell::new(u8::try_from(number % 8).map_err(text)?),
            command: Cell::new(0),
        })
    }

    pub fn command(&self) -> Outcome<CommandRef> {
        self.command.set(self.command.get() + 1);
        Ok(CommandRef::new(
            self.session.game_session,
            CommandId::new(self.command.get()).map_err(text)?,
        ))
    }
}

/// One Channel with its owner and its players.
pub struct Channel {
    pub scope: RuntimeScopeRefV1,
    pub node: NodeIncarnationProof,
    pub players: Vec<Player>,
    /// Positions are saved in this order, over all settings.
    pub written: Cell<u64>,
}

/// The database, and the directory with the recovery fence that belongs to it.
pub struct World {
    pub url: String,
    pub fence: PathBuf,
}

pub fn generation() -> Outcome<ScopeOwnershipGeneration> {
    ScopeOwnershipGeneration::new(1).map_err(text)
}

pub fn world_id() -> Outcome<WorldId> {
    WorldId::decode(&WORLD).map_err(text)
}

fn scope(channel: u32) -> Outcome<RuntimeScopeRefV1> {
    let channel = ChannelId::decode(&id(CHANNEL, channel)).map_err(text)?;
    Ok(RuntimeScopeRefV1::channel(world_id()?, channel))
}

pub fn recovery(world: &World) -> Outcome<CharacterRecoveryStore> {
    CharacterRecoveryStore::open(&world.fence.join(FENCE), "character-primary", "game-ops")
        .map_err(text)
}

/// The error of a connection may name its host and user, so nobody sees it.
pub async fn admin(url: &str) -> Outcome<sqlx::PgPool> {
    sqlx::PgPool::connect(url)
        .await
        .map_err(|_| "the database does not answer under the given URL".into())
}

pub fn root(url: &str) -> Outcome<DurabilityRoot> {
    DurabilityRoot::connect_test_runtime(url).map_err(|_| "the URL is no database URL".into())
}

/// Change rows as no role of the game may.
pub async fn outside_of_play(
    pool: &sqlx::PgPool,
    query: sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments>,
) -> Outcome {
    let mut tx = pool.begin().await.map_err(text)?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .map_err(text)?;
    query.execute(&mut *tx).await.map_err(text)?;
    tx.commit().await.map_err(text)
}

pub async fn findings(world: &World) -> Outcome<Vec<(String, String)>> {
    let pool = admin(&world.url).await?;
    let found =
        sqlx::query_as("SELECT item_instance_id::text, finding FROM game_item_custody_findings()")
            .fetch_all(&pool)
            .await
            .map_err(text)?;
    pool.close().await;
    Ok(found)
}

// ---- the seed ----

pub async fn seed(url: &str, players: usize, connections: u32) -> Outcome<(World, Vec<Channel>)> {
    let pool = admin(url).await?;
    refuse_unless_empty(&pool, connections).await?;
    let mut migrating = sqlx::PgConnection::connect(url)
        .await
        .map_err(|_| "the database does not answer under the given URL".to_owned())?;
    oteryn_gameplay_durability::migrate_before_type2_activation_for_test(&mut migrating)
        .await
        .map_err(text)?;
    migrating.close().await.map_err(text)?;

    let world = World {
        url: url.to_owned(),
        fence: fence_directory()?,
    };
    let root = root(url)?;
    root.maintain_ready_once().await.map_err(text)?;
    let recovery = recovery(&world)?;
    {
        let fresh = recovery
            .authorize_fresh_store(id(RECOVERY, 0), 100)
            .map_err(text)?;
        root.admit_fresh_character_recovery(&fresh)
            .await
            .map_err(text)?;
    }
    let mut channels = Vec::new();
    let players = u32::try_from(players).map_err(text)?;
    sqlx::query(
        "INSERT INTO game_character_interpretations VALUES \
         (1,'profile-1','ruleset-1','content-1','starter-1',1)",
    )
    .execute(&pool)
    .await
    .map_err(text)?;
    for number in 0..CHANNELS {
        let mut channel = Channel {
            scope: scope(number)?,
            node: register(&root, number).await?,
            players: Vec::new(),
            written: Cell::new(0),
        };
        for player in number * players..(number + 1) * players {
            seed_character(&pool, player, number).await?;
            channel.players.push(Player::new(player, number)?);
        }
        own_channel(&pool, &root, &channel, number).await?;
        channels.push(channel);
    }

    let seal = recovery.seal_current().map_err(text)?;
    let authority = root.open_character_authority(&seal).await.map_err(text)?;
    let seeder = Seeder {
        pool: &pool,
        root: &root,
        authority: &authority,
    };
    for (channel, number) in channels.iter_mut().zip(0..) {
        let Channel { node, players, .. } = channel;
        for player in &*players {
            seeder.wear_backpack(node, player).await?;
        }
        activate(&pool, number).await?;
        for player in players {
            seeder.fill_backpack(node, player).await?;
        }
    }
    drop(authority);
    root.close_test_pools().await;
    pool.close().await;
    Ok((world, channels))
}

async fn refuse_unless_empty(pool: &sqlx::PgPool, connections: u32) -> Outcome {
    let (used, powerful, most): (bool, bool, i32) = sqlx::query_as(
        "SELECT to_regclass('game_character_roots') IS NOT NULL, \
                (SELECT rolsuper FROM pg_roles WHERE rolname = session_user), \
                current_setting('max_connections')::int",
    )
    .fetch_one(pool)
    .await
    .map_err(text)?;
    if used {
        let characters: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_character_roots)")
                .fetch_one(pool)
                .await
                .map_err(text)?;
        if characters {
            return Err("this database has Characters. The load needs an empty one".into());
        }
    }
    if !powerful {
        return Err("the user of the URL has to be a superuser of a disposable server".into());
    }
    if i64::from(most) < i64::from(connections) {
        return Err(format!(
            "the server allows {most} connections and this run needs {connections}"
        ));
    }
    Ok(())
}

fn fence_directory() -> Outcome<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let parent = std::env::temp_dir().join(format!("oteryn-channel-load-{}", std::process::id()));
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    // The store wants a private directory in a private one.
    builder.create(&parent).map_err(text)?;
    builder.create(parent.join(FENCE)).map_err(text)?;
    Ok(parent)
}

async fn register(root: &DurabilityRoot, number: u32) -> Outcome<NodeIncarnationProof> {
    let secret = BootstrapSecret::from_bytes([u8::try_from(number + 1).map_err(text)?; 32]);
    let launch = LaunchBinding::new(&format!("channel-load-launch-{number}")).map_err(text)?;
    let node = NodeId::decode(&id(NODE, number)).map_err(text)?;
    root.issue_node_bootstrap_authorization(&secret, &launch, None)
        .await
        .map_err(text)?;
    root.register_node_incarnation(&secret, &launch, node)
        .await
        .map_err(text)
}

/// "Load Babadaca" and so on: only letters, and no other Character has it.
fn name(number: u32) -> String {
    let mut name = "Load B".to_owned();
    for digit in [1_000, 100, 10, 1].map(|place| number / place % 10) {
        name.push('a');
        name.extend("bcdfghjklm".chars().nth(digit as usize));
    }
    name.push('a');
    name
}

/// What the first command of a Character binds, as the control plane sent it.
fn bootstrap_binding(number: u32) -> Outcome<Vec<u8>> {
    let mut binding = vec![2];
    binding.extend_from_slice(&id(DECISION, number));
    binding.extend_from_slice(&(i64::from(number) + 1).to_be_bytes());
    binding.extend_from_slice(&id(OPERATION, number));
    binding.extend_from_slice(&id(ACCOUNT, number));
    binding.extend_from_slice(&WORLD);
    binding.extend_from_slice(&1_i64.to_be_bytes());
    binding.extend_from_slice(&120_i64.to_be_bytes());
    let name = name(number);
    for value in ["profile-1", RULESET, CONTENT, "starter-1", &name] {
        binding.extend_from_slice(&u16::try_from(value.len()).map_err(text)?.to_be_bytes());
        binding.extend_from_slice(value.as_bytes());
    }
    Ok(binding)
}

/// A Character of level 9 with its bootstrap receipt and a session on `channel`.
async fn seed_character(pool: &sqlx::PgPool, number: u32, channel: u32) -> Outcome {
    let mut tx = pool.begin().await.map_err(text)?;
    let binding = bootstrap_binding(number)?;
    let revision = i64::from(number) + 1;
    let (account, character) = (id(ACCOUNT, number), id(CHARACTER, number));
    let (session, channel) = (id(SESSION, number), id(CHANNEL, channel));
    let (operation, decision) = (id(OPERATION, number), id(DECISION, number));
    let name = name(number);
    let statements = [
        sqlx::query("INSERT INTO game_character_account_guards VALUES (encode($1,'hex')::uuid)")
            .bind(account.as_slice()),
        sqlx::query(
            "INSERT INTO game_character_roots VALUES \
             (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
              1,1,'profile-1','ruleset-1','content-1','starter-1',$4)",
        )
        .bind(character.as_slice())
        .bind(account.as_slice())
        .bind(WORLD.as_slice())
        .bind(name.as_str()),
        sqlx::query(
            "INSERT INTO game_character_operation_receipts(\
               operation_id,command_binding,account_id,character_id,world_id,character_revision,\
               event_id,occurred_at,server_build_id,transaction_id,issuer_decision_id,\
               intent_source_revision,issued_at_source,expires_at_source) \
             VALUES (encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,\
               encode($5,'hex')::uuid,1,encode($6,'hex')::uuid,1,'load/1',\
               encode($7,'hex')::uuid,encode($8,'hex')::uuid,$9,1,120)",
        )
        .bind(operation.as_slice())
        .bind(binding.as_slice())
        .bind(account.as_slice())
        .bind(character.as_slice())
        .bind(WORLD.as_slice())
        .bind(id(EVENT, number).to_vec())
        .bind(id(TRANSACTION, number).to_vec())
        .bind(decision.as_slice())
        .bind(revision),
        // The one floor names the newest decision.
        sqlx::query(
            "INSERT INTO game_character_bootstrap_intent_floors VALUES \
             (1,$1,encode($2,'hex')::uuid,$3) \
             ON CONFLICT (issuer_scope) DO UPDATE SET source_revision = excluded.source_revision, \
               issuer_decision_id = excluded.issuer_decision_id, \
               intent_binding = excluded.intent_binding",
        )
        .bind(revision)
        .bind(decision.as_slice())
        .bind(binding.as_slice()),
        sqlx::query(
            "INSERT INTO game_character_progression_state VALUES \
             (encode($1,'hex')::uuid,1,9,6500,'profile-1','ruleset-1','content-1',\
              'simulation-1','evidence-1','declaration-1','policy-1','reward-1')",
        )
        .bind(character.as_slice()),
        sqlx::query(
            "INSERT INTO game_durability_reconnect_sessions(\
               game_session_id,account_id,character_id,world_id,runtime_scope_kind,\
               runtime_scope_world_id,runtime_scope_channel_id,control_loss_epoch,\
               original_grace_deadline,predecessor_generation,character_lease_generation,\
               scope_ownership_generation,current_generation,current_transport_ref,session_state) \
             VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
               encode($4,'hex')::uuid,1,encode($4,'hex')::uuid,encode($5,'hex')::uuid,\
               1,999999,1,1,1,1,$1,1)",
        )
        .bind(session.as_slice())
        .bind(account.as_slice())
        .bind(character.as_slice())
        .bind(WORLD.as_slice())
        .bind(channel.as_slice()),
        sqlx::query(
            "INSERT INTO game_durability_admission_account_guards VALUES \
             (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
              1,'load',1,'account-current',1,0,'{}')",
        )
        .bind(account.as_slice())
        .bind(character.as_slice())
        .bind(session.as_slice()),
        sqlx::query(
            "INSERT INTO game_durability_admission_character_guards VALUES \
             (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
              true,1,encode($4,'hex')::uuid,1,'load',1,'character-current',1,0,'{}')",
        )
        .bind(character.as_slice())
        .bind(account.as_slice())
        .bind(WORLD.as_slice())
        .bind(session.as_slice()),
    ];
    for statement in statements {
        statement.execute(&mut *tx).await.map_err(text)?;
    }
    tx.commit().await.map_err(text)
}

// ---- the owner of a Channel ----

struct Readiness(AdmissionAuthorityPublicationChangeV1);

impl oteryn_game_server::foundation::fnd04_verifier::fresh_source_sealed::Sealed for Readiness {}

impl AdmissionAuthorityOwningPublisherV1 for Readiness {
    fn resolve_publication(
        &self,
        _now: i64,
    ) -> Result<Vec<AdmissionAuthorityPublicationChangeV1>, AdmissionAuthorityPublicationErrorV1>
    {
        Ok(vec![self.0.clone()])
    }
}

/// Give the Channel to its node and make it ready.
async fn own_channel(
    pool: &sqlx::PgPool,
    root: &DurabilityRoot,
    channel: &Channel,
    number: u32,
) -> Outcome {
    let id = id(CHANNEL, number);
    for operation in [1_i16, 4] {
        sqlx::query(
            "INSERT INTO game_control_scope_grants (control_role, world_id, channel_id, operation) \
             VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3)",
        )
        .bind(WORLD.as_slice())
        .bind(id.as_slice())
        .bind(operation)
        .execute(pool)
        .await
        .map_err(text)?;
    }
    let operator: String = sqlx::query_scalar("SELECT session_user::text")
        .fetch_one(pool)
        .await
        .map_err(text)?;
    let writer = RuntimeScopeAssignmentWriter::open(root.clone(), "channel-load-writer")
        .await
        .map_err(text)?;
    let assigned = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([u8::try_from(number + 1).map_err(text)?; 32]),
            actor: ControlActor::new(&operator).map_err(text)?,
            command: AssignmentCommand::Assign {
                scope: channel.scope,
                target: channel.node.fact(),
            },
        })
        .await
        .map_err(text)?;
    if !matches!(assigned, AssignmentOutcome::Committed(_)) {
        return Err(format!("the Channel was not assigned: {assigned:?}"));
    }
    if number == 0 {
        publish_readiness(pool, root, channel).await?;
    } else {
        // The readiness of the first Channel, under the key of this one: kind, World, Channel.
        let first = self::id(CHANNEL, 0);
        let copy = sqlx::query(
            "INSERT INTO game_durability_admission_runtime_guards \
             SELECT overlay(scope_key placing $1 from 18), ownership_generation, \
                    ready, publication_revision, source_authority, source_revision, \
                    decision_identity, source_observed_at, clock_uncertainty_seconds, change_json \
               FROM game_durability_admission_runtime_guards \
              WHERE substring(scope_key from 18) = $2",
        )
        .bind(id.as_slice())
        .bind(first.as_slice());
        outside_of_play(pool, copy).await?;
    }
    Ok(())
}

/// The first content of the Channel. Its players have their backpacks already.
async fn activate(pool: &sqlx::PgPool, number: u32) -> Outcome {
    sqlx::query(
        "SELECT game_content_record_activation(encode($1,'hex')::uuid, \
         encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)",
    )
    .bind(WORLD.as_slice())
    .bind(id(CHANNEL, number).as_slice())
    .bind(DIGEST.as_slice())
    .bind([2_u8; 32].as_slice())
    .bind([3_u8; 32].as_slice())
    .execute(pool)
    .await
    .map_err(text)?;
    Ok(())
}

async fn publish_readiness(
    pool: &sqlx::PgPool,
    root: &DurabilityRoot,
    channel: &Channel,
) -> Outcome {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
            .fetch_one(pool)
            .await
            .map_err(text)?;
    let ready = Readiness(AdmissionAuthorityPublicationChangeV1 {
        key: AdmissionAuthorityGuardKeyV1::Runtime(channel.scope),
        source: AdmissionPublicationSourceV1 {
            authority: "game-runtime-publisher".into(),
            purpose: AdmissionPublicationPurposeV1::RuntimeOwnershipAndReadiness,
            source_revision: 1,
            decision_identity: "channel-load-ready-1".into(),
            source_observed_at: now,
            clock_uncertainty_seconds: 0,
        },
        precondition: AdmissionPublicationPreconditionV1::Bootstrap {
            restored_publication_high_water: Some(0),
        },
        publication_revision: 1,
        state: AdmissionAuthorityGuardStateV1::Runtime {
            ownership_generation: 1,
            ready: true,
            route_revision: "route-1".into(),
            runtime_observation_revision: "runtime-1".into(),
            protocol_major: 1,
            transport_profile: 1,
            ruleset_revision: RULESET.into(),
            content_revision: CONTENT.into(),
            map_revision: MAP.into(),
            world_policy_revision: "world-policy-1".into(),
            offer_revision: "offer-1".into(),
        },
    });
    let publication = AdmissionAuthorityPublicationV1::prepare(&ready, now).map_err(text)?;
    let answer = root
        .publish_runtime_readiness(&channel.node, &publication)
        .await
        .map_err(text)?;
    if answer != GuardPublicationDisposition::Applied {
        return Err(format!("the Channel is not ready: {answer:?}"));
    }
    Ok(())
}

// ---- what the players carry ----

struct Seeder<'a, 'f, 's> {
    pool: &'a sqlx::PgPool,
    root: &'a DurabilityRoot,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
}

impl Seeder<'_, '_, '_> {
    async fn wear_backpack(&self, node: &NodeIncarnationProof, player: &Player) -> Outcome {
        let worn = self
            .mint(node, player.fence.runtime_scope, BACKPACK, 1)
            .await?;
        let request = ItemTransferRequest {
            destination: ItemTransferDestination::ContainerSlot,
            item: backpack(),
            backpack: None,
            ..to_backpack(player.command()?, worn, BACKPACK)
        };
        self.transfer(node, player.fence, request).await
    }

    /// A bag, runes and two stones.
    async fn fill_backpack(&self, node: &NodeIncarnationProof, player: &mut Player) -> Outcome {
        self.initialize_equipment(node, player).await?;
        player.bag = self.carry(node, player, BAG, 1).await?;
        player.rune = self.carry(node, player, RUNE, RUNES).await?;
        player.stones = [
            self.carry(node, player, STONE, 1).await?,
            self.carry(node, player, STONE, 1).await?,
        ];
        Ok(())
    }

    async fn initialize_equipment(&self, node: &NodeIncarnationProof, player: &Player) -> Outcome {
        let mut tx = self.pool.begin().await.map_err(text)?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await
            .map_err(text)?;
        let equipment = assert_equipment_authority_in_transaction(
            &mut tx,
            self.root,
            self.authority,
            node,
            &player.fence,
            player.command()?,
            DIGEST,
        )
        .await
        .map_err(text)?;
        initialize_equipment_in_transaction(&mut tx, &equipment)
            .await
            .map_err(text)?;
        tx.commit().await.map_err(text)
    }

    async fn carry(
        &self,
        node: &NodeIncarnationProof,
        player: &Player,
        key: &str,
        quantity: u32,
    ) -> Outcome<[u8; 16]> {
        let item = self
            .mint(node, player.fence.runtime_scope, key, quantity)
            .await?;
        let request = to_backpack(player.command()?, item, key);
        self.transfer(node, player.fence, request).await?;
        Ok(item)
    }

    async fn mint(
        &self,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        key: &str,
        quantity: u32,
    ) -> Outcome<[u8; 16]> {
        let request = ItemMintRequest {
            cause: ItemMintCause::for_test_scope(
                scope,
                generation()?,
                new_actor(),
                1,
                definition("LootTable", "fixture:loot.load"),
                "fixture:purpose.drop".into(),
                0,
            ),
            item: definition("Item", key),
            quantity,
            ground: ground(cell(1, 2, 3)),
            content_revision: CONTENT.into(),
            ruleset_revision: RULESET.into(),
            sim_revision: SIMULATION.into(),
        };
        let mut candidate = self
            .root
            .freeze_item_mint(self.authority, node, request)
            .await
            .map_err(text)?;
        let permit = candidate.fresh_death_lane_permit().await;
        let minted = self
            .root
            .commit_item_mint(&permit, self.authority, node, &mut candidate)
            .await
            .map_err(text)?;
        match minted {
            ItemMintOutcome::Committed(item) => Ok(item.item_instance_id),
            ItemMintOutcome::AlreadyCommitted(_) => Err("a new item was there already".into()),
        }
    }

    async fn transfer(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemTransferRequest,
    ) -> Outcome {
        let mut candidate = self
            .root
            .freeze_item_transfer(self.authority, node, fence, request, &TEST_WEIGHTS)
            .await
            .map_err(text)?;
        let permit = SpellLanePermit::of_fresh_scope(fence.runtime_scope)
            .await
            .map_err(text)?;
        let moved = self
            .root
            .commit_item_transfer(
                &permit,
                self.authority,
                node,
                fence,
                &mut candidate,
                &TEST_WEIGHTS,
            )
            .await
            .map_err(text)?;
        match moved {
            ItemTransferOutcome::Committed(_) => Ok(()),
            ItemTransferOutcome::AlreadyCommitted(_) => Err("a new move was there already".into()),
        }
    }
}

pub fn ground(spatial_position: Vec<u8>) -> GroundPlacement {
    GroundPlacement {
        spatial_position,
        corpse_ref: PLACE.to_vec(),
        map_revision: MAP.into(),
        content_revision: CONTENT.into(),
        native_room_placement_context: PLACE.to_vec(),
    }
}
