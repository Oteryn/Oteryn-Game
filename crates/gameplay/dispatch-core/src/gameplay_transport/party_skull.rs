//! The hints that a party icon of an observer changed, and the Channel's one copy of what its
//! observers' icons are drawn from.
use crate::durability::world_party;
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnectOptions, PgListener, PgPoolOptions};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

mod scene;
pub use scene::{IconTurn, PartyIconPeer, PartyIconScene, ReadTurn, SceneKey};

/// One observer's subscription, and when it was last told that its icons changed.
#[derive(Default)]
struct Recipient {
    sender: watch::Sender<()>,
    told: Option<Instant>,
}

impl Recipient {
    fn tell(&mut self) {
        self.told = Some(Instant::now());
        self.sender.send_replace(());
    }
}

/// Transient hints keyed by the opaque tokens of live observers.
/// A subscription lives with the serving connection.
#[derive(Default)]
pub struct PartyIconUpdates {
    recipients: std::sync::Mutex<BTreeMap<String, Recipient>>,
    scene: std::sync::Mutex<scene::Board>,
}

fn token(character: [u8; 16]) -> String {
    Sha256::digest(character)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl PartyIconUpdates {
    pub fn subscribe(&self, character: [u8; 16]) -> Option<watch::Receiver<()>> {
        let mut recipients = self.recipients.lock().ok()?;
        recipients.retain(|_, recipient| recipient.sender.receiver_count() != 0);
        let recipient = recipients.entry(token(character)).or_default();
        // A connection that has just joined is shown nothing read before it joined.
        recipient.told = Some(Instant::now());
        Some(recipient.sender.subscribe())
    }

    pub fn publish(&self, tokens: &str) {
        if let Ok(mut recipients) = self.recipients.lock() {
            for token in tokens.split(',') {
                if let Some(recipient) = recipients.get_mut(token) {
                    recipient.tell();
                }
            }
        }
    }

    pub async fn receive(&self, listener: &mut PgListener) -> Result<bool, sqlx::Error> {
        let Some(notice) = listener.try_recv().await? else {
            return Ok(false);
        };
        self.publish(notice.payload());
        Ok(true)
    }

    pub async fn listen(&self, world: [u8; 16], options: PgConnectOptions) {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(2))
            .max_lifetime(None)
            .idle_timeout(None)
            .connect_lazy_with(options);
        let topic = world_party::ingress::party_icon_topic(world);
        loop {
            let subscription = tokio::time::timeout(Duration::from_secs(2), async {
                let mut listener = PgListener::connect_with(&pool).await?;
                listener.eager_reconnect(false);
                listener.listen(&topic).await?;
                Ok::<_, sqlx::Error>(listener)
            });
            if let Ok(Ok(mut listener)) = subscription.await {
                // Catch a change committed while the listener was disconnected.
                if let Ok(mut recipients) = self.recipients.lock() {
                    for recipient in recipients.values_mut() {
                        recipient.tell();
                    }
                }
                while matches!(self.receive(&mut listener).await, Ok(true)) {}
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}
