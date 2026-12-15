//! #3760 6g durable owed Quest Collect fixtures: outcome rows, a genuinely minted numbered key,
//! the M01c Collect catalogue with an optional actor admission, and the payout calls.
#![allow(
    dead_code,
    reason = "the owed Collect cases and the M01c fixture use different parts"
)]

use super::TestResult;
use super::fixture::{Harness, debug};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::item_move::{LoopMoveResult, LoopTarget};
use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use oteryn_gameplay_quests::quest::authored_bindings::{Bindings, Trigger};
use std::sync::Arc;

/// The M01c Collect (`super::m01c_collection_fixtures::BINDING`): key 5010 sets the track to 1.
pub(super) const KEY: &str = "oteryn:quest-collection/m01c/black-knight-key";
pub(super) const TRACK: &str = "oteryn:quest-progress/m01c/collected";
pub(super) const EXTRA_OUTPUT_ITEM: &str = "oteryn:item.tibia.i3031";
const KEY_ITEM: &str = "oteryn:item.tibia.i2969";

/// One outcome row: `(state, reason, source)`.
pub(super) type Outcome = Option<(i16, Option<String>, i16)>;

/// The M01c binding attached to an empty content catalogue, with `admission` as the quest's
/// authored actor admission when given.
pub(super) fn m01c_catalogue(
    admission: Option<serde_json::Value>,
) -> TestResult<Arc<QuestStateCatalogue>> {
    let mut document: serde_json::Value =
        serde_json::from_str(super::m01c_collection_fixtures::BINDING)?;
    if let Some(admission) = admission {
        document["quests"][0]["admission"] = admission;
    }
    attach_collection(document)
}

pub(super) fn extra_output_catalogue() -> TestResult<Arc<QuestStateCatalogue>> {
    let mut document: serde_json::Value =
        serde_json::from_str(super::m01c_collection_fixtures::BINDING)?;
    document["quests"][0]["stages"][0]["trigger"]["collection"]["items"] =
        serde_json::json!([{"item": EXTRA_OUTPUT_ITEM, "count": 1}]);
    attach_collection(document)
}

fn attach_collection(document: serde_json::Value) -> TestResult<Arc<QuestStateCatalogue>> {
    let bindings = Bindings::parse(&serde_json::to_vec(&document)?).map_err(debug)?;
    let base = QuestStateCatalogue::empty("content-1").ok_or("fixture catalogue")?;
    Ok(Arc::new(bindings.attach(&base).map_err(debug)?))
}

/// The definition identity the origin transaction stores for the authored Collect `key`.
pub(super) fn collection_identity(catalogue: &QuestStateCatalogue, key: &str) -> TestResult<[u8; 32]> {
    let collection = catalogue
        .authored_bindings()
        .ok_or("authored bindings")?
        .quests
        .iter()
        .flat_map(|quest| &quest.stages)
        .find_map(|stage| match &stage.trigger {
            Trigger::Collect { collection } if collection.key == key => Some(collection),
            _ => None,
        })
        .ok_or("authored Collect")?;
    Ok(collection.definition_identity()?)
}

/// A state-1 row as the origin transaction writes it (source 1, a committed loop move).
pub(super) async fn seed_owed(
    h: &Harness,
    character: &[u8],
    session: GameSessionId,
    command: u64,
    key: &str,
    identity: [u8; 32],
    occurrence: Option<(&[u8], i64)>,
) -> TestResult {
    sqlx::query(
        "INSERT INTO game_quest_collect_outcome(character_id,game_session_id,command_id,transition_key,source,definition_identity,origin_world_id,origin_reset_epoch) \
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,1,$5,encode($6,'hex')::uuid,$7::text::numeric)",
    )
    .bind(character)
    .bind(session.as_bytes().as_slice())
    .bind(command.to_string())
    .bind(key)
    .bind(identity.as_slice())
    .bind(occurrence.map(|(world, _)| world))
    .bind(occurrence.map(|(_, epoch)| epoch.to_string()))
    .execute(&h.pool)
    .await?;
    Ok(())
}

pub(super) async fn outcome(h: &Harness, command: u64, key: &str) -> TestResult<Outcome> {
    Ok(sqlx::query_as::<_, (i16, Option<String>, i16)>(
        "SELECT state,reason,source FROM game_quest_collect_outcome \
         WHERE command_id=$1::text::numeric AND transition_key=$2",
    )
    .bind(command.to_string())
    .bind(key)
    .fetch_optional(&h.pool)
    .await?)
}

pub(super) async fn outcome_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_collect_outcome")
            .fetch_one(&h.pool)
            .await?,
    )
}

/// Quest receipts of `key`, of one cause ordinal when given.
pub(super) async fn receipts(h: &Harness, key: &str, ordinal: Option<u64>) -> TestResult<i64> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM game_character_quest_receipts \
         WHERE transition_key=$1 AND ($2::text IS NULL OR cause_ordinal=$2::text::numeric)",
    )
    .bind(key)
    .bind(ordinal.map(|ordinal| ordinal.to_string()))
    .fetch_one(&h.pool)
    .await?)
}

/// Quest receipts of `key` whose cause is exactly `(session, ordinal)`.
pub(super) async fn receipts_of_cause(
    h: &Harness,
    key: &str,
    session: GameSessionId,
    ordinal: u64,
) -> TestResult<i64> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM game_character_quest_receipts \
         WHERE transition_key=$1 AND cause_id=encode($2,'hex')::uuid AND cause_ordinal=$3::text::numeric",
    )
    .bind(key)
    .bind(session.as_bytes().as_slice())
    .bind(ordinal.to_string())
    .fetch_one(&h.pool)
    .await?)
}

/// The stored track value, or 0 while no row exists.
pub(super) async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)::bigint",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}

/// Every stored track, ordered by key.
pub(super) async fn tracks(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT coalesce(jsonb_agg(jsonb_build_array(track_key,value) ORDER BY track_key),'[]'::jsonb) \
         FROM game_character_quest_tracks",
    )
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn key_number(h: &Harness, item: [u8; 16]) -> TestResult<Option<i32>> {
    Ok(sqlx::query_scalar::<_, i32>(
        "SELECT key_number FROM game_item_keys WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_optional(&h.pool)
    .await?)
}

pub(super) async fn gameplay_fence(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult<CurrentCharacterGameplayFence> {
    Ok(owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?)
}

/// MINT one numbered key into the main backpack through the reward claim owner, outside any
/// Collect probe, so the mint itself decides no owed row.
pub(super) async fn mint_key(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    command: u64,
    number: u16,
) -> TestResult<[u8; 16]> {
    use crate::durability::reward_claim_mint::RewardClaimMintOutcome;

    let mut request = reward_request(owner, fence, command, KEY_ITEM)?;
    request.key_number = Some(number);
    let mut candidate = owner
        .root
        .freeze_reward_claim_mint(owner.character, owner.holder, fence, request)
        .await
        .map_err(debug)?;
    let (RewardClaimMintOutcome::Committed(minted)
    | RewardClaimMintOutcome::AlreadyCommitted(minted)) = owner
        .root
        .commit_reward_claim_mint(owner.character, owner.holder, fence, &mut candidate)
        .await
        .map_err(debug)?;
    Ok(minted.item_instance_id)
}

pub(super) fn reward_request(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    command: u64,
    root: &str,
) -> TestResult<crate::durability::reward_claim_mint::RewardClaimMintRequest> {
    use crate::durability::{
        item_mint::TypedDefinitionRef,
        reward_claim_mint::RewardClaimMintRequest,
    };
    use crate::gameplay_transport::item_ref_admission::generation_item_facts;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native")?;
    let definition = |item: &str| TypedDefinitionRef {
        family: "Item".into(),
        production_key: item.into(),
        revision_ref: "definition-r1".into(),
    };
    Ok(RewardClaimMintRequest {
            cooldown_hours: None,
        additional_items: Vec::new(),
        backpack_outputs: false,
        command: CommandRef::new(
            fence.game_session_id,
            CommandId::new(command).map_err(debug)?,
        ),
        claim: TypedDefinitionRef {
            family: "RewardClaim".into(),
            production_key: format!("fixture:quest-collect-owed.{command}"),
            revision_ref: "definition-r1".into(),
        },
        source_placement: "fixture:quest-collect-owed".into(),
        item: generation_item_facts(native, &definition(root)).map_err(debug)?,
        quantity: 1,
        contents: Vec::new(),
        root_text: None,
        root_fluid_subtype: None,
        root_charges_remaining: None,
        backpack: generation_item_facts(native, &definition("oteryn:item.tibia.i2854"))
            .map_err(debug)?,
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
        achievement: None,
        quest_transition: None,
        key_number: None,
    })
}

pub(super) async fn mint_bundle(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    mut request: crate::durability::reward_claim_mint::RewardClaimMintRequest,
) -> TestResult<[u8; 16]> {
    use crate::durability::reward_claim_mint::RewardClaimMintOutcome;
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native rewards")?;
    request.content_revision = format!(
        "sha256:{}",
        native.source_digest().iter().map(|byte| format!("{byte:02x}")).collect::<String>()
    );
    let weights = NativeItemWeights(native);
    let mut candidate = owner
        .root
        .freeze_reward_claim_mint_weighted(owner.character, owner.holder, fence, request, &weights)
        .await
        .map_err(debug)?;
    let (outcome, _) = owner.root.commit_reward_claim_mint_weighted_noticed(
        owner.character, owner.holder, fence, &mut candidate, None, &weights,
    ).await.map_err(debug)?;
    let (RewardClaimMintOutcome::Committed(minted)
    | RewardClaimMintOutcome::AlreadyCommitted(minted)) = outcome;
    Ok(minted.item_instance_id)
}

/// One whole-stack command 9 through the composed owner, as the connection dispatches it.
pub(super) async fn move_item(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    command: u64,
    item: [u8; 16],
    target: LoopTarget,
) -> LoopMoveResult {
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
    use crate::gameplay_transport::item_move::LoopMove;
    use crate::gameplay_transport::item_view::ItemKey;
    owner
        .move_loop_item(
            actor,
            UseCommand {
                game_session_id: fence.game_session_id,
                command_id: command,
                item_fence: Some(fence),
            },
            LoopMove {
                item: ItemKey::Instance(item),
                count: None,
                target,
                slot: None,
            },
        )
        .await
}

/// The owed payout of `(origin, key)` under `fence`, in the Character's revision slot.
pub(super) async fn pay(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
    origin: CommandRef,
    key: &str,
) -> TestResult<Result<QuestTransitionOutcome, CharacterProgressionError>> {
    let catalogue = Arc::clone(owner.quest_catalogue.as_ref().ok_or("catalogue")?);
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    Ok(slot
        .pay_owed_quest_collect(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            origin,
            key.into(),
            catalogue,
            &owner.premium_coordinator,
        )
        .await)
}

/// A direct legacy (not owed) commit of `key` with `cause`, under the current fence of `session`.
pub(super) async fn legacy_commit(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    cause: CommandRef,
    key: &str,
) -> TestResult<Result<QuestTransitionOutcome, CharacterProgressionError>> {
    let fence = gameplay_fence(owner, session).await?;
    let catalogue = Arc::clone(owner.quest_catalogue.as_ref().ok_or("catalogue")?);
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    Ok(slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key.into(),
                cause: QuestCause::Command(cause),
            },
            catalogue,
        )
        .await)
}


// Start with the pre-3598 schema for receipt writes, then apply the actual migration
// to this isolated fixture database before resuming the pending command.
pub(super) async fn remove_collect_schema(h: &Harness) -> TestResult {
    sqlx::raw_sql(
        "DROP TABLE game_quest_collect_outcome;
         ALTER TABLE game_item_loop_move_receipts DROP COLUMN IF EXISTS pre_collect_outcome;
         ALTER TABLE game_item_transfer_receipts DROP COLUMN IF EXISTS pre_collect_outcome;",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

pub(super) async fn install_collect_schema(h: &Harness) -> TestResult {
    let migration = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 3598)
        .ok_or("Collect outcome migration")?;
    sqlx::raw_sql(migration.sql.clone()).execute(&h.pool).await?;
    Ok(())
}
