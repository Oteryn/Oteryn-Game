//! What Platform accepted is cleared on a busy database without a second send, and the
//! watermark moves again after that.
use crate::bestiary_postgres_harness::{Harness, TestResult, configured_admin, debug, runtime};
use crate::durability::account_characters_projection::AccountCharactersStore;
use crate::durability::character_services_projection::CharacterServicesStore;
use crate::durability::{CheckoutOutcome, DB_PASS_DEADLINE, DurabilityRoot, IssuedSemanticPass};
use crate::native_admission_source::account_characters::{
    self as roster, Delivery, EpochFence, FenceUnusable, ProjectionSink,
};
use crate::native_admission_source::character_services_projection as services;
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::runtime_status::{NotDelivered, SystemClock};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SOURCE: &str = "oteryn:character-services:primary";
/// Longer than a publisher waits for its turn once.
const HELD: Duration = Duration::from_millis(1300);

fn run(
    tag: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                let h = Harness::create(admin, tag, true).await.map_err(debug)?;
                let result = case(&h).await.map_err(debug);
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "publisher case panicked")?
        .map_err(Into::into)
}

struct Fence(u64);
impl EpochFence for Fence {
    fn read(&mut self) -> Result<u64, FenceUnusable> {
        Ok(self.0)
    }
    fn persist(&mut self, epoch: u64) -> Result<(), FenceUnusable> {
        self.0 = epoch;
        Ok(())
    }
}

/// Platform: it accepts everything. With its first accepted snapshot another owner takes
/// the database holder, so clearing that snapshot meets a busy holder.
#[derive(Clone)]
struct Platform {
    root: DurabilityRoot,
    snapshot: Operation,
    snapshots: Arc<Mutex<Vec<String>>>,
    held: Arc<Mutex<Option<IssuedSemanticPass>>>,
}
impl Platform {
    fn new(h: &Harness, snapshot: Operation) -> Self {
        Self {
            root: h.root.clone(),
            snapshot,
            snapshots: Arc::default(),
            held: Arc::default(),
        }
    }
    fn accept(&self, operation: Operation, body: &str) -> Result<(), ()> {
        if operation != self.snapshot {
            return Ok(());
        }
        let mut snapshots = self.snapshots.lock().map_err(|_| ())?;
        snapshots.push(body.to_owned());
        if snapshots.len() == 1 {
            let CheckoutOutcome::Acquired(pass) =
                self.root.checkout_semantic_pass().checkout_outcome()
            else {
                return Err(());
            };
            *self.held.lock().map_err(|_| ())? = Some(pass);
        }
        Ok(())
    }
    fn sent(&self) -> TestResult<usize> {
        Ok(self.snapshots.lock().map_err(debug)?.len())
    }
    /// Give the holder back `HELD` after it was taken.
    async fn release(&self) -> TestResult {
        loop {
            let held = self.held.lock().map_err(debug)?.is_some();
            if held {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(HELD).await;
        let pass = self.held.lock().map_err(debug)?.take().ok_or("held pass")?;
        pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
        Ok(())
    }
}
impl ProjectionSink for Platform {
    async fn send(&mut self, operation: Operation, body: &str) -> Result<Delivery, NotDelivered> {
        self.accept(operation, body)
            .map(|()| Delivery::Accepted)
            .map_err(|()| NotDelivered::Unavailable)
    }
}
impl services::Peer for Platform {
    async fn send(&mut self, operation: Operation, body: &str) -> Result<(), services::Failure> {
        self.accept(operation, body)
            .map_err(|()| services::Failure::Retry(None))
    }
}

async fn epoch(h: &Harness) -> TestResult<u64> {
    let epoch: i64 =
        sqlx::query_scalar("SELECT projection_epoch FROM game_character_account_projection_epoch")
            .fetch_one(&h.pool)
            .await?;
    Ok(u64::try_from(epoch)?)
}

#[test]
fn accepted_roster_is_cleared_on_a_busy_holder_and_the_watermark_moves() -> TestResult {
    run("roster_busy_holder", async |h| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let rows = "game_character_account_projection_outbox";
        assert_ne!(h.count(rows).await?, 0);
        let platform = Platform::new(h, Operation::PublishAccountCharactersV1);
        let mut publisher = roster::Publisher::new(
            SystemClock::default(),
            AccountCharactersStore {
                root: &h.root,
                authority: &authority,
            },
            platform.clone(),
            Fence(epoch(h).await?),
            "oteryn:account-characters:primary".into(),
            DB_PASS_DEADLINE,
        );
        let (cleared, released) = tokio::join!(publisher.step(), platform.release());
        released?;
        assert!(
            cleared,
            "the accepted roster must be cleared in its own step"
        );
        assert_eq!(platform.sent()?, 1);
        assert_eq!(h.count(rows).await?, 0);
        let facts = h
            .root
            .account_characters_watermark_facts(&authority)
            .await
            .map_err(debug)?;
        assert_eq!(facts.oldest_undelivered_ms, None);
        assert!(!publisher.step().await, "nothing is left to send");
        assert_eq!(platform.sent()?, 1);
        Ok(())
    })
}

#[test]
fn accepted_service_state_is_acknowledged_on_a_busy_holder_without_a_second_send() -> TestResult {
    run("services_busy_holder", async |h| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let platform = Platform::new(h, Operation::PublishCharacterServiceStateV2);
        let mut publisher = services::Publisher::new(
            SystemClock::default(),
            CharacterServicesStore {
                root: &h.root,
                authority: &authority,
                proof: &h.node,
            },
            platform.clone(),
            Fence(epoch(h).await?),
            SOURCE.into(),
            DB_PASS_DEADLINE,
        );
        let undelivered =
            "game_character_service_outbox WHERE projection_revision>delivered_revision";
        let publish = async {
            // The first steps enumerate the Characters; the step that sends finds the holder
            // taken for longer than it waits, and a later step records the acknowledgement.
            for _ in 0..100 {
                if publisher.step().await {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err("the accepted service state was never acknowledged")
        };
        let (published, released) = tokio::join!(publish, platform.release());
        released?;
        published?;
        assert_eq!(platform.sent()?, 1, "an accepted state is not sent again");
        assert_eq!(h.count(undelivered).await?, 0);
        Ok(())
    })
}
