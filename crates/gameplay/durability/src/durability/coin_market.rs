//! Fenced Game gold custody and durable Platform coin intents. No Game coin balance exists.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::assert_session_fence;
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation};
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::foundation::WorldId;
use oteryn_gameplay_native_admission_source::coins::{ReceiptProof, Request as PlatformRequest};
use oteryn_protocol_oteryn::coin_market::Request;
use serde_json::{Value, json};
use sqlx::{PgConnection, Row};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
#[path = "coin_market/finish.rs"]
mod finish;
#[path = "coin_market/gift.rs"]
mod gift;
#[path = "coin_market/jobs.rs"]
mod jobs;
#[path = "coin_market/prepare.rs"]
mod prepare;
type Result<T> = std::result::Result<T, DurabilityError>;
type Work<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;
fn invalid() -> DurabilityError {
    DurabilityError::InvalidStoredState
}
#[derive(Clone)]
pub struct CoinOwner {
    root: DurabilityRoot,
    recovery: CharacterRecoveryFenceV1,
    node: NodeIncarnationProof,
    world: WorldId,
    fence: Option<CurrentCharacterItemFence>,
}
struct Identity {
    account: Option<String>,
    actor: Option<String>,
    world: String,
}
impl Identity {
    fn account(&self) -> Result<&str> {
        self.account.as_deref().ok_or_else(invalid)
    }
    fn actor(&self) -> Result<&str> {
        self.actor.as_deref().ok_or_else(invalid)
    }
}
#[derive(Debug, Clone)]
pub struct Pending {
    pub operation: String,
    pub request: PlatformRequest,
    reservation_attempt: Option<String>,
    refund_due: bool,
}
/// A reservation attempt that never went to Platform: World, operation and attempt id.
type UnsentAttempt = (WorldId, String, String);
pub(super) type UnsentAttempts = Arc<Mutex<Vec<UnsentAttempt>>>;
/// The attempt that one scheduling write records. Without an acknowledged COMMIT the
/// caller sends nothing, so on drop the attempt joins the unsent ones.
struct ScheduledAttempt {
    unsent: UnsentAttempts,
    attempt: Mutex<Option<UnsentAttempt>>,
}
impl ScheduledAttempt {
    fn record(&self, attempt: Option<UnsentAttempt>) -> Result<()> {
        *self.attempt.lock().map_err(|_| invalid())? = attempt;
        Ok(())
    }
}
impl Drop for ScheduledAttempt {
    fn drop(&mut self) {
        if let Ok(attempt) = self.attempt.get_mut()
            && let Some(attempt) = attempt.take()
            && let Ok(mut unsent) = self.unsent.lock()
        {
            unsent.push(attempt);
        }
    }
}
impl DurabilityRoot {
    pub fn coin_owner(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        world: WorldId,
        fence: Option<CurrentCharacterItemFence>,
    ) -> Result<CoinOwner> {
        if fence.is_some_and(|f| f.runtime_scope.world_id() != world) {
            return Err(invalid());
        }
        Ok(CoinOwner {
            root: self.clone(),
            recovery: authority
                .record_for(self)
                .map_err(|_| DurabilityError::Unavailable)?,
            node: node.clone(),
            world,
            fence,
        })
    }
}
/// Whether [`CoinOwner::tick`] has an offer to expire or a pair to match in World `$1`.
const MARKET_WORK: &str = "SELECT EXISTS(SELECT 1 FROM game_coin_market_offers
    WHERE world_id=$1::uuid AND state=1 AND expires_at<=clock_timestamp())
  OR EXISTS(SELECT 1 FROM game_coin_market_offers b JOIN game_coin_market_offers s
      ON s.world_id=b.world_id AND s.side=2 AND s.state=1 AND s.account_id<>b.account_id
         AND s.price<=b.price
    WHERE b.world_id=$1::uuid AND b.side=1 AND b.state=1)";
/// Whether [`CoinOwner::pending`] has an operation to send in World `$1`.
const PENDING_WORK: &str = "SELECT EXISTS(SELECT 1 FROM game_coin_operations
    WHERE world_id=$1::uuid AND next_attempt<=clock_timestamp()
      AND (phase=0 OR (phase=2 AND kind='reserve' AND held_gold>0)))";
impl CoinOwner {
    /// The worker asks every second. A tick without work leaves the write connection alone;
    /// the write that follows a yes proves the node and the World again.
    async fn finds(&self, question: &'static str) -> Result<bool> {
        let world = uuid(self.world.as_bytes())?;
        self.root
            .run_look_in_turn(self.recovery.clone(), move |tx| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar(question)
                        .bind(world)
                        .fetch_one(&mut **tx)
                        .await?)
                })
            })
            .await
    }
    async fn run<T: Send + 'static>(
        &self,
        work: impl for<'a> FnOnce(&'a mut PgConnection, Identity) -> Work<'a, T> + Send + 'static,
    ) -> Result<T> {
        let recovery = self.recovery.clone();
        let node = self.node.clone();
        let fence = self.fence;
        let world = self.world;
        self.root.issue_semantic_pass_in_turn().await?.run(move |holder,deadline|Box::pin(async move{
   let mut tx=begin_semantic_transaction(holder,deadline).await?;assert_recovery_fence(&mut tx,&recovery).await?;lock_admission_relations(&mut tx).await?;
   let identity=if let Some(fence)=fence {
    let account=assert_session_fence(&mut tx,&fence,&node).await?.map_err(|_|invalid())?;
    Identity{account:Some(account),actor:Some(uuid(fence.character_id.as_bytes())?),world:uuid(world.as_bytes())?}
   }else{
    if !prove_current_incarnation(&mut tx,&node).await?{return Err(invalid());}
    let fact=node.fact();
    let owned:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_runtime_scope_assignments WHERE world_id=encode($1,'hex')::uuid AND state=1 AND holder_node_id=encode($2,'hex')::uuid AND holder_registration_revision=$3::text::numeric)").bind(world.as_bytes().as_slice()).bind(fact.node_id().as_bytes().as_slice()).bind(fact.registration_revision().to_string()).fetch_one(&mut *tx).await?;
    if !owned{return Err(invalid());}
    Identity{account:None,actor:None,world:uuid(world.as_bytes())?}
   };
   sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:coin-book:'||$1,0))").bind(&identity.world).execute(&mut *tx).await?;
   let value=work(&mut tx,identity).await?;commit_semantic_transaction(tx,deadline).await?;Ok(value)
  })).await
    }
    pub async fn account(&self) -> Result<String> {
        self.run(|_, id| Box::pin(async move { Ok(id.account()?.to_owned()) }))
            .await
    }
    pub async fn prepare(&self, request: Request) -> Result<Value> {
        self.run(move |tx, id| Box::pin(async move { prepare::execute(tx, id, request).await }))
            .await
    }
    pub async fn pending(&self) -> Result<Option<Pending>> {
        let world = self.world;
        let unsent: Vec<UnsentAttempt> = self
            .root
            .unsent_coin_attempts
            .lock()
            .map_err(|_| invalid())?
            .iter()
            .filter(|(of, ..)| *of == world)
            .cloned()
            .collect();
        if unsent.is_empty() && !self.finds(PENDING_WORK).await? {
            return Ok(None);
        }
        let retired = unsent.clone();
        let scheduled = Arc::new(ScheduledAttempt {
            unsent: Arc::clone(&self.root.unsent_coin_attempts),
            attempt: Mutex::new(None),
        });
        let recorded = Arc::clone(&scheduled);
        let pending = self.run(move |tx, id| {
            Box::pin(async move {
                // Their scheduling COMMIT may have succeeded, but Platform never saw them.
                for (_, operation, attempt) in &unsent {
                    sqlx::query(
                        "UPDATE game_coin_operations
                            SET reservation_attempts=array_remove(reservation_attempts,$2::uuid)
                          WHERE operation_id=$1::uuid AND $2::uuid=ANY(reservation_attempts)",
                    )
                    .bind(operation)
                    .bind(attempt)
                    .execute(&mut *tx)
                    .await?;
                }
                let row = sqlx::query(
                    "SELECT operation_id::text,kind,account_id::text,seller::text,buyer::text,
                        reservation_id::text,amount,price,phase
                   FROM game_coin_operations
                  WHERE world_id=$1::uuid AND next_attempt<=clock_timestamp()
                    AND (phase=0 OR (phase=2 AND kind='reserve' AND held_gold>0))
                  ORDER BY next_attempt,created_at,game_coin_operations.operation_id LIMIT 1",
                )
                .bind(&id.world)
                .fetch_optional(&mut *tx)
                .await?;
                let Some(row) = row else {
                    return Ok(None);
                };
                let mut pending = pending_of(&row)?;
                // Every attempt moves behind work already due, even if the worker
                // crashes or committing the receipt (or local refund) fails.
                pending.reservation_attempt = sqlx::query_scalar(
                    "WITH attempt AS (SELECT CASE WHEN $2 THEN game_character_uuid_v7() END AS token)
                     UPDATE game_coin_operations
                        SET next_attempt=clock_timestamp()+interval '10 seconds',
                            attempts=attempts+CASE WHEN phase=0 THEN 1 ELSE 0 END,
                            reservation_attempts=CASE
                                WHEN token IS NULL THEN reservation_attempts
                                WHEN reservation_attempts IS NOT NULL THEN array_append(reservation_attempts, token) END
                       FROM attempt WHERE operation_id=$1::uuid RETURNING token::text",
                )
                .bind(&pending.operation)
                .bind(!pending.refund_due && matches!(pending.request, PlatformRequest::Reserve { .. }))
                .fetch_one(tx)
                .await?;
                recorded.record(pending.reservation_attempt.clone().map(|attempt| {
                    (world, pending.operation.clone(), attempt)
                }))?;
                Ok(Some(pending))
            })
        }).await?;
        scheduled.record(None)?;
        if !retired.is_empty() {
            self.root
                .unsent_coin_attempts
                .lock()
                .map_err(|_| invalid())?
                .retain(|attempt| !retired.contains(attempt));
        }
        match pending {
            Some(p) if p.refund_due => {
                self.refund_fee(p.operation).await?;
                Ok(None)
            }
            other => Ok(other),
        }
    }
    async fn refund_fee(&self, operation: String) -> Result<()> {
        self.run(move |tx, id| {
            Box::pin(async move { finish::refund_fee(tx, &id.world, &operation).await })
        })
        .await
    }
    pub async fn finish(&self, operation: String, proof: ReceiptProof) -> Result<()> {
        self.run(move |tx, id| {
            Box::pin(async move { finish::execute(tx, &id.world, &operation, &proof).await })
        })
        .await
    }
    /// A decoded Platform reply: it answered this attempt and committed nothing.
    pub async fn failure(&self, pending: Pending, code: String) -> Result<()> {
        self.record_failure(pending, code, true).await
    }
    /// No decoded reply: the attempt may still commit, so only a receipt can end it.
    pub async fn unacknowledged(&self, pending: Pending) -> Result<()> {
        self.record_failure(pending, "unavailable".into(), false)
            .await
    }
    async fn record_failure(&self, pending: Pending, code: String, decoded: bool) -> Result<()> {
        let refund = self
            .run(move |tx, id| {
                Box::pin(async move {
                    if code.len() > 64 {
                        return Err(invalid());
                    }
                    // No decoded refusal commits a mutation; only 409/422 are final.
                    // A decoded 503 retires its attempt but keeps the intent retrying.
                    let refused = matches!(
                        code.as_str(),
                        "insufficient_transferable"
                            | "account_inactive"
                            | "transfer_blocked"
                            | "unknown_account"
                            | "idempotency_conflict"
                            | "invalid"
                    );
                    // Only the responding attempt can be retired. A transport failure
                    // permanently requires an exact receipt, even across worker restarts.
                    let row = sqlx::query(
                        "UPDATE game_coin_operations
                        SET last_error=$3, next_attempt=clock_timestamp()+interval '5 seconds',
                            reservation_attempts=CASE
                              WHEN $4::uuid IS NULL THEN reservation_attempts
                              WHEN $5 THEN array_remove(reservation_attempts,$4::uuid) END
                      WHERE operation_id=$1::uuid AND world_id=$2::uuid AND phase=0
                        AND ($4::uuid IS NULL OR reservation_attempts IS NULL
                             OR $4::uuid=ANY(reservation_attempts))
                      RETURNING kind, cardinality(reservation_attempts)=0 AS idle",
                    )
                    .bind(&pending.operation)
                    .bind(&id.world)
                    .bind(code)
                    .bind(&pending.reservation_attempt)
                    .bind(decoded)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(row) = row else {
                        return Ok(None);
                    };
                    if !refused
                        || pending.reservation_attempt.is_none()
                        || row.try_get::<Option<bool>, _>("idle")? != Some(true)
                    {
                        return Ok(None);
                    }
                    let sell = row.try_get::<&str, _>("kind")? == "reserve";
                    sqlx::query(
                        "UPDATE game_coin_operations SET phase=$2 WHERE operation_id=$1::uuid",
                    )
                    .bind(&pending.operation)
                    .bind(if sell { 2_i16 } else { 1_i16 })
                    .execute(&mut *tx)
                    .await?;
                    if sell {
                        sqlx::query(
                            "UPDATE game_coin_market_offers SET state=3,remaining=0
                                  WHERE offer_id=$1::uuid AND state=0",
                        )
                        .bind(&pending.operation)
                        .execute(tx)
                        .await?;
                    }
                    Ok(sell.then_some(pending.operation))
                })
            })
            .await?;
        // Commit the refusal before attempting the credit. A full bank or crash
        // leaves only a local fee refund due, never another Platform reservation.
        if let Some(operation) = refund {
            self.refund_fee(operation).await?;
        }
        Ok(())
    }
    pub async fn tick(&self) -> Result<()> {
        if !self.finds(MARKET_WORK).await? {
            return Ok(());
        }
        self.run(|tx, id| Box::pin(async move { jobs::tick(tx, &id.world).await }))
            .await
    }
    pub async fn view(&self, own: bool, cursor: String) -> Result<Value> {
        let page = if cursor.is_empty() {
            0
        } else {
            cursor.parse::<i64>().map_err(|_| invalid())?
        };
        if !(0..=if own { 6 } else { 13 }).contains(&page) {
            return Err(invalid());
        }
        self.run(move |tx, id| Box::pin(async move { view_page(tx, id, own, page).await }))
            .await
    }

    pub async fn detail(&self, operation: String) -> Result<Value> {
        self.run(move |tx,id|Box::pin(async move{
  let r=sqlx::query("SELECT o.operation_id::text,o.kind,o.amount,o.price,o.phase,o.last_error,r.canonical_receipt FROM game_coin_operations o LEFT JOIN game_coin_receipts r USING(operation_id) WHERE o.operation_id=$1::uuid AND $2::uuid IN(o.account_id,o.seller,o.buyer) LIMIT 1").bind(operation).bind(id.account()?).fetch_optional(tx).await?;
  let Some(r)=r else{return Ok(json!({"result":"not_found"}));};
  let receipt=r.try_get::<Option<String>,_>("canonical_receipt")?.map(|s|serde_json::from_str::<Value>(&s).map_err(|_|invalid())).transpose()?;
  let viewer=id.account()?.to_owned();
  let receipt=receipt.map(|value|public_receipt(value,&viewer));
  let phase=r.try_get::<i16,_>("phase")?;let error=r.try_get::<String,_>("last_error")?;
  Ok(json!({"result":settled_result(phase,&error),"operation":r.try_get::<String,_>("operation_id")?,"kind":r.try_get::<String,_>("kind")?,"amount":r.try_get::<i64,_>("amount")?,"price":r.try_get::<i64,_>("price")?,"pending":phase!=1,"error":error,"receipt":receipt}))
 })).await
    }
}
/// The reply result of an operation: one that a final Platform refusal closed reports
/// that refusal, so the client does not show it as confirmed.
fn settled_result(phase: i16, error: &str) -> &str {
    if phase == 1 && !error.is_empty() {
        error
    } else {
        "ok"
    }
}
fn pending_of(r: &sqlx::postgres::PgRow) -> Result<Pending> {
    let operation: String = r.try_get("operation_id")?;
    let kind: String = r.try_get("kind")?;
    let amount = u64::try_from(r.try_get::<i64, _>("amount")?).map_err(|_| invalid())?;
    let request = match kind.as_str() {
        "reserve" | "reserve_take" => PlatformRequest::Reserve {
            operation: operation.clone(),
            account: r.try_get("seller")?,
            amount,
            price: u64::try_from(r.try_get::<i64, _>("price")?).map_err(|_| invalid())?,
        },
        "settle" => PlatformRequest::Settle {
            operation: operation.clone(),
            reservation: r.try_get("reservation_id")?,
            buyer: r.try_get("buyer")?,
            amount,
        },
        "transfer" => PlatformRequest::Transfer {
            operation: operation.clone(),
            account: r.try_get("seller")?,
            recipient: r.try_get("buyer")?,
            amount,
        },
        "release" => PlatformRequest::Release {
            operation: operation.clone(),
            account: r.try_get("seller")?,
            reservation: r.try_get("reservation_id")?,
        },
        _ => return Err(invalid()),
    };
    Ok(Pending {
        operation,
        request,
        reservation_attempt: None,
        refund_due: r.try_get::<i16, _>("phase")? == 2,
    })
}
fn uuid(bytes: &[u8]) -> Result<String> {
    if bytes.len() != 16 {
        return Err(invalid());
    }
    let h = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}
#[allow(
    clippy::too_many_arguments,
    reason = "One gold movement explicitly binds its operation, account, actor, World and conservation deltas"
)]
async fn gold(
    tx: &mut PgConnection,
    op: &str,
    account: &str,
    actor: &str,
    world: &str,
    label: &str,
    delta: i64,
    escrow: i64,
    burn: i64,
) -> Result<()> {
    sqlx::query("SELECT game_coin_gold_move(game_market_identity($1::uuid,$6),$1::uuid,$2::uuid,$3::uuid,$4::uuid,$5,$7,$8)").bind(op).bind(account).bind(actor).bind(world).bind(delta).bind(label).bind(escrow).bind(burn).execute(tx).await?;
    Ok(())
}
async fn lock_accounts(tx: &mut PgConnection, world: &str, accounts: &[String]) -> Result<()> {
    sqlx::query("SELECT account_id FROM game_character_account_guards WHERE account_id::text=ANY($1) ORDER BY account_id FOR UPDATE").bind(accounts).fetch_all(&mut *tx).await?;
    let mut accounts = accounts.to_vec();
    accounts.sort();
    accounts.dedup();
    for a in &accounts {
        sqlx::query("INSERT INTO game_account_bank_balances(account_id,world_id,balance) VALUES($1::uuid,$2::uuid,0) ON CONFLICT DO NOTHING").bind(a).bind(world).execute(&mut *tx).await?;
    }
    sqlx::query("SELECT account_id FROM game_account_bank_balances WHERE world_id=$1::uuid AND account_id::text=ANY($2) ORDER BY account_id FOR UPDATE").bind(world).bind(&accounts).fetch_all(tx).await?;
    Ok(())
}

/// Party-bound projection: a counterparty may see a receipt but never another wallet snapshot.
pub fn public_receipt(mut value: Value, viewer: &str) -> Value {
    if let Some(object) = value.get_mut("receipt").and_then(Value::as_object_mut) {
        if object.get("account_id").and_then(Value::as_str) != Some(viewer) {
            for field in [
                "transferable_after",
                "non_transferable_after",
                "reserved_after",
            ] {
                object.remove(field);
            }
        }
        object.remove("account_id");
        object.remove("counterparty_account_id");
    }
    value
}

async fn view_page(tx: &mut PgConnection, id: Identity, own: bool, page: i64) -> Result<Value> {
    let rows=sqlx::query("WITH visible AS(SELECT o.*,row_number() OVER(PARTITION BY side ORDER BY CASE WHEN side=2 THEN price END,CASE WHEN side=1 THEN -price END,created_at,offer_id) AS side_row FROM game_coin_market_offers o WHERE world_id=$1::uuid AND (($2 AND account_id=$3::uuid AND state IN(0,1,2)) OR (NOT $2 AND state=1 AND expires_at>clock_timestamp()))) SELECT o.offer_id::text,c.name,o.side,o.amount,o.remaining,o.price,o.state,extract(epoch FROM o.expires_at)::bigint AS expires FROM visible o JOIN game_character_roots c ON c.character_id=o.character_id WHERE $2 OR o.side_row<=700 ORDER BY o.side,CASE WHEN $2 THEN -extract(epoch FROM o.created_at) END,CASE WHEN o.side=2 THEN o.price END,CASE WHEN o.side=1 THEN -o.price END,o.created_at,o.offer_id LIMIT 101 OFFSET $4").bind(&id.world).bind(own).bind(id.account()?).bind(page*100).fetch_all(&mut *tx).await?;
    let next = if rows.len() > 100 && page < if own { 6 } else { 13 } {
        Some((page + 1).to_string())
    } else {
        None
    };
    let rows=rows.iter().take(100).map(|r|Ok(json!({"offer":r.try_get::<String,_>("offer_id")?,"name":r.try_get::<String,_>("name")?,"side":if r.try_get::<i16,_>("side")?==1{"buy"}else{"sell"},"amount":r.try_get::<i64,_>("amount")?,"remaining":r.try_get::<i64,_>("remaining")?,"price":r.try_get::<i64,_>("price")?,"state":r.try_get::<i16,_>("state")?,"expires":r.try_get::<i64,_>("expires")?}))).collect::<Result<Vec<_>>>()?;
    let mut recent = Vec::new();
    if own {
        for r in sqlx::query("SELECT operation_id::text,kind,amount,phase,last_error FROM game_coin_operations WHERE account_id=$1::uuid AND world_id=$2::uuid ORDER BY created_at DESC,game_coin_operations.operation_id DESC LIMIT 100").bind(id.account()?).bind(&id.world).fetch_all(&mut *tx).await?{recent.push(json!({"operation":r.try_get::<String,_>("operation_id")?,"kind":r.try_get::<String,_>("kind")?,"amount":r.try_get::<i64,_>("amount")?,"pending":r.try_get::<i16,_>("phase")?!=1,"error":r.try_get::<String,_>("last_error")?}));}
    }
    Ok(json!({"result":"ok","offers":rows,"next_offer_cursor":next,"recent_operations":recent}))
}

#[cfg(test)]
mod offer_page_tests {
    use super::*;
    type TestResult = std::result::Result<(), Box<dyn std::error::Error + Send + Sync>>;

    fn check_pages(public: bool) -> TestResult {
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async move {
                use sqlx::Connection;
                let Ok(url) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()); };
                let mut connection = sqlx::PgConnection::connect(&url).await?;
                let mut tx = connection.begin().await?;
                sqlx::raw_sql("CREATE TEMP TABLE game_character_roots(character_id uuid,name text);
                    CREATE TEMP TABLE game_coin_market_offers(offer_id uuid,world_id uuid,account_id uuid,character_id uuid,side smallint,amount bigint,remaining bigint,price bigint,state smallint,expires_at timestamptz,created_at timestamptz);
                    CREATE TEMP TABLE game_coin_operations(operation_id uuid,kind text,amount bigint,phase smallint,last_error text,account_id uuid,world_id uuid,created_at timestamptz);
                    INSERT INTO game_character_roots VALUES('00000000-0000-7000-8000-000000000999','Trader');").execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_coin_market_offers SELECT ('00000000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,'00000000-0000-7000-8000-000000000999','00000000-0000-7000-8000-000000000999','00000000-0000-7000-8000-000000000999',CASE WHEN n=701 AND NOT $1 THEN 2 ELSE 1 END,25,25,CASE WHEN n=701 THEN 1 ELSE 100 END,CASE WHEN $1 OR n=701 THEN 1 ELSE 3 END,clock_timestamp()+CASE WHEN n=701 THEN interval '1 day' ELSE interval '-1 day' END,clock_timestamp() FROM generate_series(1,701) n").bind(public).execute(&mut *tx).await?;
                let mut found = false;
                let mut expired = false;
                for page in 0..if public { 14 } else { 7 } {
                    let id = Identity { account: Some("00000000-0000-7000-8000-000000000999".into()), actor: None, world: "00000000-0000-7000-8000-000000000999".into() };
                    let result = view_page(&mut tx, id, !public, page).await?;
                    for offer in result["offers"].as_array().ok_or("missing offers")? {
                        found |= offer["offer"] == "00000000-0000-7000-8000-000000000701";
                        expired |= public && offer["offer"] != "00000000-0000-7000-8000-000000000701";
                    }
                    if result["next_offer_cursor"].is_null() { break; }
                }
                assert!(found, "actionable offer hidden by historical rows");
                assert!(!expired, "expired offers entered the public ranking");
                Ok(())
            })
        })?.join().map_err(|_| "test thread panicked")?
    }

    #[test]
    fn own_actionable_offers_survive_closed_history() -> TestResult {
        check_pages(false)
    }

    #[test]
    fn public_offer_ranking_excludes_expired() -> TestResult {
        check_pages(true)
    }
}
