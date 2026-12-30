//! LOOP-MAP-1 fenced Character writer. The existing fee owner performs coins/bank/audit.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, assert_gameplay_fence, numeric_u64,
    observe_gameplay_fence, state_matches_root,
};
use super::db::{begin_type2_transaction, lock_admission_relations};
use super::item_fee_burn::{
    FeeBurnCause, FeeBurnError, FeeBurnOutcome, FeeBurnRequest, FeeChangeFacts,
    burn_fee_in_transaction,
};
use super::item_mint_audit::Type2Transaction;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::cyclopedia::{BasicArea, MapAction, MapProgress, MapRefusal, Point};
use crate::foundation::CommandRef;
use oteryn_protocol_oteryn::cyclopedia::{MapResult, encode_result};
use sqlx::Row;
use std::collections::BTreeSet;

mod milestones;
mod notice;
pub(super) mod discovery;
mod respawn;
mod raid_warnings;
mod speed;
mod storage;
mod world;
pub use raid_warnings::{CommittedRaidPlan, CyclopediaRaidWarnings};
pub use speed::CyclopediaDiscovery;
pub use world::{CyclopediaEpochError, CyclopediaWorldBinding};

pub type DiscoveryRoster = std::sync::Arc<[(u32, u32)]>;

#[derive(Debug, Clone)]
pub struct MapRequest {
    pub command: CommandRef,
    pub action: MapAction,
    pub binding: [u8; 32],
    pub occurrence: [u8; 16],
    pub bundle: [u8; 32],
    pub epoch: u64,
    pub area: u32,
    pub legacy_area: u32,
    pub main_areas: BTreeSet<u32>,
    pub subarea: Option<u32>,
    pub subareas: Vec<(u32, u32)>,
    pub milestone_subareas: DiscoveryRoster,
    pub pool: Vec<Point>,
    pub at: Point,
    pub fee: Option<FeeChangeFacts>,
    pub transaction: [u8; 16],
    pub event: [u8; 16],
    pub now: i64,
}
pub struct CyclopediaCommit {
    pub bytes: Vec<u8>,
    /// True only when this invocation committed a newly discovered subarea.
    pub discovered_now: bool,
    pub area_notice: Option<&'static str>,
}

pub trait CyclopediaPremiumGate: Sync {
    fn premium(
        &self,
        tx: &mut Type2Transaction<'_>,
        account: [u8; 16],
    ) -> impl Future<Output = Result<bool, DurabilityError>> + Send;
}
impl DurabilityRoot {
    pub(super) async fn commit_cyclopedia<G: CyclopediaPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: MapRequest,
        gate: &G,
    ) -> Result<(u64, Vec<u8>, bool, Option<&'static str>), CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let mut gate = gate;
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut gate, move |holder, deadline, _gate| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if request.command.game_session_id() != fence.game_session_id || !(1..=1024).contains(&request.area) || !(1..=1024).contains(&request.legacy_area) || !request.main_areas.contains(&request.area) || request.subarea.is_none_or(|id| !request.subareas.contains(&(request.area,id))) || request.subareas.len() > 512 || request.pool.len() > 128 || request.pool.len() < 7 || request.now <= 0 {
                return Ok(Err(CharacterProgressionError::InvalidInput));
            }
            if request.milestone_subareas.len() > request.subareas.len() {
                return Ok(Err(CharacterProgressionError::InvalidInput));
            }
            let receipt_query = || sqlx::query("SELECT binding,result FROM game_character_cyclopedia_receipts WHERE character_id=encode($1,'hex')::uuid AND command_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric")
                .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(request.command.command_id().get().to_string());
            let mut receipt = receipt_query().fetch_optional(&mut **tx).await?;
            let root = if receipt.is_some() {
                observe_gameplay_fence(&mut tx, &fence, &node).await?
            } else {
                assert_gameplay_fence(&mut tx, &fence, &node).await?
            };
            let root = match root { Ok(root) => root, Err(error) => return Ok(Err(error)) };
            const STATE: &str = "SELECT character_revision::text,level,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid";
            let query = if receipt.is_some() { STATE.to_owned() } else { format!("{STATE} FOR UPDATE") };
            let state = sqlx::query(sqlx::AssertSqlSafe(query))
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
            if numeric_u64(&state,"character_revision")? != root.revision || !state_matches_root(&state,&root) {
                return Ok(Err(CharacterProgressionError::ProgressionContextMismatch));
            }
            let pending: bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid)")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
            if pending { return Ok(Err(CharacterProgressionError::RespawnPending)); }
            if receipt.is_none() {
                receipt = receipt_query().fetch_optional(&mut **tx).await?;
            }
            if let Some(row) = receipt {
                if row.try_get::<Vec<u8>,_>("binding")? != request.binding { return Ok(Err(CharacterProgressionError::ConflictingOccurrence)); }
                return Ok(Ok((root.revision,row.try_get("result")?,false,None)));
            }
            // A pending reset holds admission's relation fence; active epoch and bundle must
            // still match this boot. No client value chooses either.
            let epoch = sqlx::query("SELECT a.reset_epoch::text,e.target_digest FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid FOR SHARE OF a")
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
            if !epoch.as_ref().is_some_and(|r| numeric_u64(r,"reset_epoch").ok()==Some(request.epoch) && r.try_get::<Vec<u8>,_>("target_digest").ok().as_deref()==Some(request.bundle.as_slice())) {
                return Ok(Err(CharacterProgressionError::AuthorityRejected));
            }
            let world = fence.runtime_scope.world_id();
            let improved = respawn::prepare(&mut tx, world, request.bundle, request.epoch, &request.main_areas, request.legacy_area)
                .await?.contains(&request.area);
            let area=BasicArea::embedded().ok_or(DurabilityError::InvalidStoredState)?;
            let (mut progress, materialized_legacy)=storage::load(&mut tx,&fence,&request).await?;
            let subarea=request.subarea.ok_or(DurabilityError::InvalidStoredState)?;
            let current=progress.subareas.get_mut(&subarea).ok_or(DurabilityError::InvalidStoredState)?;
            let was_discovered=current.discovered;
            let outcome=area.apply(current,request.action,&request.pool,request.at,false,&request.occurrence);
            let current=progress.subareas.get(&subarea).ok_or(DurabilityError::InvalidStoredState)?;
            let completion = progress.completion(&request.milestone_subareas);
            let percent = completion.area(request.area).percent();
            let changed = match outcome {
                Ok(changed)=>changed,
                Err(reason)=> {
                    let code=match reason { MapRefusal::Invalid=>1, MapRefusal::PremiumRequired=>2, MapRefusal::AlreadyDiscovered=>3, MapRefusal::NoExploration=>4, MapRefusal::InsufficientPool=>5 };
                    let pool=storage::pool(&mut tx,world,request.bundle,request.area).await?;
                    return Ok(Ok((root.revision,projection(code,root.revision,current,pool,improved,&request,percent)?,false,None)));
                }
            };
            // On prepared days, the gold owner locks root, coins and bank before the area pool.
            let donation=if let MapAction::Donate(amount)=request.action {
                if crate::domain::cyclopedia::DonationAmount::new(i64::from(amount)).is_err() { return Ok(Err(CharacterProgressionError::InvalidInput)); }
                if improved {
                    let pool=storage::pool(&mut tx,world,request.bundle,request.area).await?;
                    let bytes=projection(7,root.revision,current,pool,improved,&request,percent)?;
                    storage::save(&mut tx,&fence,&request,&progress,false,0,pool,pool,&bytes).await?;
                    tx.commit(deadline).await?;
                    return Ok(Ok((root.revision,bytes,false,None)));
                }
                let Some(change)=request.fee.clone() else { return Ok(Err(CharacterProgressionError::InvalidInput)); };
                let fee=FeeBurnRequest { cause:FeeBurnCause::AreaDonation {world:fence.runtime_scope.world_id(),area:request.area,occurrence:request.occurrence},fee_gold_units:u64::from(amount),transaction_id:request.transaction,event_id:request.event,occurred_at_unix_ms:request.now,server_build_id:crate::durability::character_authority::SERVER_BUILD_ID.into(),change };
                match burn_fee_in_transaction(&mut tx,&fence,&fee).await {
                    Ok(FeeBurnOutcome::Burned(_))=>(),
                    Ok(FeeBurnOutcome::AlreadyBurned(_))=>return Err(DurabilityError::InvalidStoredState),
                    Err(FeeBurnError::InsufficientFunds|FeeBurnError::ChangeDoesNotFit|FeeBurnError::CapacityExceeded)=> {
                        let pool=storage::pool(&mut tx,world,request.bundle,request.area).await?;
                        return Ok(Ok((root.revision,projection(6,root.revision,current,pool,improved,&request,percent)?,false,None)));
                    }
                    Err(FeeBurnError::Unavailable(e))=>return Err(e),
                    Err(_)=>return Ok(Err(CharacterProgressionError::InvalidInput)),
                }
                u64::from(amount)
            } else {0};
            let pool=storage::pool(&mut tx,world,request.bundle,request.area).await?;
            let pool_after=pool.checked_add(donation).filter(|v|*v<=i64::MAX as u64).ok_or(DurabilityError::InvalidStoredState)?;
            let advanced=changed || donation>0 || materialized_legacy;
            let revision=root.revision.checked_add(u64::from(advanced)).ok_or(DurabilityError::InvalidStoredState)?;
            let bytes=projection(0,revision,current,pool_after,improved,&request,percent)?;
            if request.action == MapAction::Shuffle {
                // A successful Shuffle can erase eligibility. Use the pre-reset row
                // under the current fence and commit its grants with the reset.
                milestones::reconcile(&mut tx, &fence, &request).await?;
            }
            if advanced || request.action != MapAction::Query {
                storage::save(&mut tx,&fence,&request,&progress,advanced,donation,pool,pool_after,&bytes).await?;
            }
            if matches!(request.action, MapAction::Query | MapAction::Find) {
                milestones::reconcile(&mut tx, &fence, &request).await?;
            }
            tx.commit(deadline).await?;
            let discovered_now=request.action == MapAction::Find && !was_discovered && current.discovered;
            let area_notice = if discovered_now && request.milestone_subareas.contains(&(request.area,subarea)) {
                notice::for_area(&completion, request.area)
            } else {
                None
            };
            Ok(Ok((revision,bytes,discovered_now,area_notice)))
        })).await?
    }
}
/// Titles require canonical discovery evidence from the admitted completion roster.
pub(super) fn canonical_discovery_percent(
    roster: &[(u32, u32)],
    progress: &serde_json::Value,
) -> u8 {
    let Some(subareas) = progress
        .get("subareas")
        .and_then(serde_json::Value::as_object)
    else {
        return 0;
    };
    storage::DiscoveryCompletion::new(roster, |id| {
        subareas
            .get(&id.to_string())
            .and_then(|state| state.get("discovered"))
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    })
    .mains()
    .percent()
}

#[allow(clippy::too_many_arguments, reason = "fixed bounded wire projection")]
fn projection(
    code: u8,
    revision: u64,
    progress: &MapProgress,
    pool: u64,
    improved: bool,
    request: &MapRequest,
    area_percent: u8,
) -> Result<Vec<u8>, DurabilityError> {
    let found = progress.exploration.as_ref().map_or_else(
        || if progress.discovered { 7 } else { 0 },
        |e| e.found.count_ones() as u8,
    );
    let visible = progress
        .exploration
        .as_ref()
        .map(|e| {
            e.points
                .iter()
                .enumerate()
                .filter(|(i, p)| e.found & (1 << i) == 0 && p.in_window(request.at))
                .map(|(_, p)| {
                    Ok((
                        u16::try_from(p.x).map_err(|_| DurabilityError::InvalidStoredState)?,
                        u16::try_from(p.y).map_err(|_| DurabilityError::InvalidStoredState)?,
                        i8::try_from(p.floor).map_err(|_| DurabilityError::InvalidStoredState)?,
                    ))
                })
                .collect::<Result<Vec<_>, DurabilityError>>()
        })
        .transpose()?
        .unwrap_or_default();
    encode_result(&MapResult {
        code,
        revision,
        // The v1 wire marks the current POI run complete; durable credit survives resets.
        discovered: progress.discovered && progress.exploration.is_none(),
        found,
        area_percent,
        pool,
        epoch: request.epoch,
        improved,
        visible,
    })
    .map_err(|_| DurabilityError::InvalidStoredState)
}
