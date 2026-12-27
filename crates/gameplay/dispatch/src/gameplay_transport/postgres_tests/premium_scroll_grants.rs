//! Premium scroll USE, its request row, Platform's answer and the return of a refused scroll.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::DurabilityError;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::premium_scroll::PREMIUM_SCROLL_KEY;
use crate::durability::premium_fence::{EntitlementState, PremiumEvidence, PremiumFenceOutcome};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_use::premium_scroll::publish;
use crate::gameplay_transport::item_view::ItemKey;
use crate::premium::client::PullFailure;
use crate::premium::scroll_grants::Peer;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DAY_US: i64 = 86_400_000_000;
const FIRST: u8 = 170;
const SECOND: u8 = 172;
const THIRD: u8 = 174;
const FOURTH: u8 = 176;

type Answer = Box<dyn Fn(&str) -> Result<Vec<u8>, PullFailure> + Send + Sync>;

/// Platform's stand-in: one answer for every request, and the bodies it received.
struct Platform {
    answer: Answer,
    received: Mutex<Vec<Vec<u8>>>,
}

impl Platform {
    fn new(answer: impl Fn(&str) -> Result<Vec<u8>, PullFailure> + Send + Sync + 'static) -> Self {
        Self {
            answer: Box::new(answer),
            received: Mutex::new(Vec::new()),
        }
    }

    fn received(&self) -> TestResult<Vec<Vec<u8>>> {
        Ok(self.received.lock().map_err(|_| "peer lock")?.clone())
    }
}

impl Peer for Platform {
    async fn send(&self, body: Vec<u8>) -> Result<Vec<u8>, PullFailure> {
        let receipt = serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|request| Some(request.get("receipt_id")?.as_str()?.to_owned()))
            .ok_or(PullFailure::Transport)?;
        self.received
            .lock()
            .map_err(|_| PullFailure::Transport)?
            .push(body);
        (self.answer)(&receipt)
    }
}

fn answer(receipt: &str, result: &str, reason: &str) -> Vec<u8> {
    format!(
        r#"{{"schema":"oteryn.premium_scroll_grant_answer.v1","receipt_id":"{receipt}","result":"{result}","reason":{reason}}}"#
    )
    .into_bytes()
}

#[test]
fn premium_scroll_grants_postgres_consumes_once_and_returns_a_refused_scroll_once() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(Box::pin(scenario(admin)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "premium scroll scenario panicked")??;
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    let h =
        Harness::create_with_admission_seed(admin, "premium_scroll_grants", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    // The backpack that holds the scrolls.
    super::atelier_fixtures::fixture::prepare(&h).await?;
    seed_scrolls(&h).await?;

    // The switch is off: valid evidence does not matter and nothing is consumed.
    accept(&h, 1, 100).await?;
    {
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        deps.initialize(&owner).await;
        let fence = item_fence(&owner, &deps).await?;
        assert_eq!(
            use_scroll(&mut owner, &deps, fence, 1, FIRST).await?,
            UseDisposition::NotPossible
        );
    }
    assert_eq!(item_state(&h, FIRST).await?, (1, 1));
    assert_eq!(requests(&h).await?, 0);

    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = controller.active();
    Arc::get_mut(&mut owner.states)
        .ok_or("exclusive test state")?
        .premium_scroll_grants_enabled = true;
    deps.initialize(&owner).await;
    let fence = item_fence(&owner, &deps).await?;

    // 366 days are over the limit, 365 are not.
    accept(&h, 2, 366).await?;
    assert_eq!(
        use_scroll(&mut owner, &deps, fence, 2, FIRST).await?,
        UseDisposition::NotPossible
    );
    assert_eq!(item_state(&h, FIRST).await?, (1, 1));
    assert_eq!(requests(&h).await?, 0);

    accept(&h, 3, 365).await?;
    for _ in 0..2 {
        // The second turn is a replay of the same command.
        assert_eq!(
            use_scroll(&mut owner, &deps, fence, 3, FIRST).await?,
            UseDisposition::Committed
        );
        assert_eq!(item_state(&h, FIRST).await?, (0, 2));
        assert_eq!(requests(&h).await?, 1);
    }
    let (first, first_text) = receipt(&h, FIRST).await?;
    // The 30 requested days count although the evidence cannot hold them yet.
    assert_eq!(
        use_scroll(&mut owner, &deps, fence, 4, SECOND).await?,
        UseDisposition::NotPossible
    );
    assert_eq!(item_state(&h, SECOND).await?, (1, 1));

    // No answer and a conflict keep the request pending, and neither returns the scroll.
    let silent = Platform::new(|_| Err(PullFailure::Timeout));
    publish(&h.root, &authority, &silent).await.map_err(debug)?;
    assert_eq!(silent.received()?.len(), 1);
    assert_eq!(request(&h, first).await?, (1, 1, false));
    let granting = Platform::new(|receipt| Ok(answer(receipt, "GRANTED", "null")));
    publish(&h.root, &authority, &granting)
        .await
        .map_err(debug)?;
    assert!(granting.received()?.is_empty(), "the next attempt waits");
    make_due(&h).await?;
    let conflict = Platform::new(|_| {
        Err(PullFailure::Status {
            status: 409,
            retry_after: None,
        })
    });
    publish(&h.root, &authority, &conflict)
        .await
        .map_err(debug)?;
    assert_eq!(request(&h, first).await?, (1, 2, false));

    // A restart between the request and its answer: a new authority sends the same bytes.
    drop(owner);
    drop(authority);
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    make_due(&h).await?;
    publish(&h.root, &authority, &granting)
        .await
        .map_err(debug)?;
    assert_eq!(granting.received()?, silent.received()?);
    assert_eq!(conflict.received()?, silent.received()?);
    assert_eq!(request(&h, first).await?, (2, 3, false));

    // A granted request is final: nothing gives the scroll back.
    h.root
        .answer_premium_scroll_grant(
            &authority,
            first,
            true,
            answer(&first_text, "GRANTED", "null"),
        )
        .await
        .map_err(debug)?;
    assert!(matches!(
        h.root
            .answer_premium_scroll_grant(
                &authority,
                first,
                false,
                answer(&first_text, "REFUSED", r#""LIMIT_REACHED""#),
            )
            .await,
        Err(DurabilityError::InvalidStoredState)
    ));
    assert!(
        !h.root
            .return_premium_scroll(&authority, first)
            .await
            .map_err(debug)?
    );
    assert_eq!(returned(&h).await?, 0);

    // A refusal is stored first; a later pass finds it and returns the scroll once.
    accept(&h, 4, 10).await?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = controller.active();
    Arc::get_mut(&mut owner.states)
        .ok_or("exclusive test state")?
        .premium_scroll_grants_enabled = true;
    deps.initialize(&owner).await;
    let fence = item_fence(&owner, &deps).await?;
    assert_eq!(
        use_scroll(&mut owner, &deps, fence, 5, SECOND).await?,
        UseDisposition::Committed
    );
    let (second, second_text) = receipt(&h, SECOND).await?;
    let refused = answer(&second_text, "REFUSED", r#""LIMIT_REACHED""#);
    h.root
        .answer_premium_scroll_grant(&authority, second, false, refused)
        .await
        .map_err(debug)?;
    assert_eq!(request(&h, second).await?, (3, 0, false));
    assert_eq!(returned(&h).await?, 0);
    for _ in 0..2 {
        publish(&h.root, &authority, &granting)
            .await
            .map_err(debug)?;
        assert_eq!(request(&h, second).await?, (3, 0, true));
        assert_eq!(returned(&h).await?, 1);
    }
    assert_eq!(granting.received()?.len(), 1, "a refused request is final");
    assert!(
        !h.root
            .return_premium_scroll(&authority, second)
            .await
            .map_err(debug)?
    );
    assert_eq!(returned(&h).await?, 1);
    a_stuck_request_lets_the_next_one_pass(&h, &authority, &mut owner, (&deps, fence)).await?;
    eprintln!("PREMIUM_SCROLL_GRANTS POSTGRES_CASE_COMPLETED");
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

/// Platform refuses to read one request. The same pass still sends the next one.
async fn a_stuck_request_lets_the_next_one_pass(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    (deps, fence): (&Dependencies, CurrentCharacterItemFence),
) -> TestResult {
    for (command, seed) in [(6, THIRD), (7, FOURTH)] {
        assert_eq!(
            use_scroll(owner, deps, fence, command, seed).await?,
            UseDisposition::Committed
        );
    }
    let (stuck, stuck_text) = receipt(h, THIRD).await?;
    let (next, _) = receipt(h, FOURTH).await?;
    sqlx::query(
        "UPDATE game_premium_scroll_grants \
         SET next_attempt_at_ms=CASE WHEN receipt_id=$1::uuid THEN 0 ELSE 1 END WHERE state=1",
    )
    .bind(&stuck_text)
    .execute(&h.pool)
    .await?;
    let platform = Platform::new(move |receipt| {
        if receipt == stuck_text {
            return Err(PullFailure::Status {
                status: 409,
                retry_after: None,
            });
        }
        Ok(answer(receipt, "GRANTED", "null"))
    });
    publish(&h.root, authority, &platform)
        .await
        .map_err(debug)?;
    assert_eq!(platform.received()?.len(), 2);
    assert_eq!(request(h, stuck).await?, (1, 1, false));
    assert_eq!(request(h, next).await?, (2, 1, false));
    Ok(())
}

async fn item_fence(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult<CurrentCharacterItemFence> {
    Ok(owner
        .current_quest_fence(deps.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?
        .item_fence())
}

/// One use, a second after the previous one.
async fn use_scroll(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    fence: CurrentCharacterItemFence,
    command_id: u64,
    seed: u8,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(1))
        .ok_or("advance item-use clock")?;
    Ok(owner
        .use_item(
            deps.actor,
            UseCommand {
                game_session_id: deps.admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            ItemKey::Instance(id(seed)),
        )
        .await
        .disposition)
}

/// Premium evidence with `days` whole days left, issued now.
async fn accept(h: &Harness, revision: u64, days: i64) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    let outcome = h
        .root
        .accept_premium_evidence(&PremiumEvidence {
            account_id: id(40),
            producer_revision: "1".repeat(40),
            producer_profile: crate::premium::PRODUCER_PROFILE.into(),
            product_id: crate::premium::PRODUCT_ID.into(),
            product_version: crate::premium::PRODUCT_VERSION,
            entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".into()),
            state: EntitlementState::Active,
            lifecycle_revision: revision,
            authority_revision: revision,
            effective_from_us: now - 60_000_000,
            effective_until_us: now + days * DAY_US + DAY_US / 2,
            authority_issued_at_us: now,
            authority_valid_until_us: now + 30_000_000,
            refresh_after_us: now + 10_000_000,
        })
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, PremiumFenceOutcome::Accepted(_)));
    Ok(())
}

async fn make_due(h: &Harness) -> TestResult {
    sqlx::query("UPDATE game_premium_scroll_grants SET next_attempt_at_ms=0 WHERE state=1")
        .execute(&h.pool)
        .await?;
    Ok(())
}

async fn requests(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_premium_scroll_grants g JOIN game_item_use_records u \
         ON u.transaction_id=g.receipt_id AND u.cause_kind=5300 AND u.shape=1 \
         JOIN game_item_audit_outbox a USING(transaction_id,event_id) \
         WHERE g.days=30 AND g.account_id=encode($1,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// The request's receipt, as bytes and as text.
async fn receipt(h: &Harness, seed: u8) -> TestResult<([u8; 16], String)> {
    let (bytes, text): (Vec<u8>, String) = sqlx::query_as(
        "SELECT decode(replace(receipt_id::text,'-',''),'hex'),receipt_id::text \
         FROM game_premium_scroll_grants WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(seed).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let bytes = <[u8; 16]>::try_from(bytes).map_err(|_| "receipt length")?;
    Ok((bytes, text))
}

/// State, attempts, and whether the scroll was returned.
async fn request(h: &Harness, receipt: [u8; 16]) -> TestResult<(i16, i32, bool)> {
    Ok(sqlx::query_as(
        "SELECT state,attempts,returned_item_instance_id IS NOT NULL \
         FROM game_premium_scroll_grants WHERE receipt_id=encode($1,'hex')::uuid",
    )
    .bind(receipt.as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// Returned scrolls that lie in the Character's Inbox.
async fn returned(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_inbox_deliveries d \
         JOIN game_item_instances i USING(item_instance_id) \
         WHERE d.cause_kind='PREMIUM_SCROLL_RETURN' AND d.character_id=encode($1,'hex')::uuid \
           AND i.definition_production_key=$2 AND i.quantity=1 AND i.lifecycle=1",
    )
    .bind(id(41).as_slice())
    .bind(PREMIUM_SCROLL_KEY)
    .fetch_one(&h.pool)
    .await?)
}

async fn item_state(h: &Harness, seed: u8) -> TestResult<(i64, i16)> {
    Ok(sqlx::query_as(
        "SELECT quantity,lifecycle FROM game_item_instances \
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(seed).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn seed_scrolls(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (ordinal, seed) in (2_i64..).zip([FIRST, SECOND, THIRD, FOURTH]) {
        let sql = crate::durability::item_fee_burn::test_support::item(
            seed,
            PREMIUM_SCROLL_KEY,
            "definition-r1",
            1,
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_item_container_entries(character_id,parent_item_instance_id, \
             item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES( \
             encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid, \
             encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)",
        )
        .bind(id(41).as_slice())
        .bind(id(210).as_slice())
        .bind(id(seed).as_slice())
        .bind(id(42).as_slice())
        .bind(ordinal)
        .bind(id(seed + 1).as_slice())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
