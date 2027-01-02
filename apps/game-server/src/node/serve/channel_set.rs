//! The Channels of one node process. Each has its own listener, assignment, runtime, map and
//! route; the World work beside them runs once.
use super::*;
use crate::native_admission_source::coins::CoinClient;
use crate::native_admission_source::runtime_status::certificate_key_conflicts;
use crate::node::config::FurtherChannelConfig;

/// What a further Channel has of its own, read before any socket is bound.
pub(super) struct FurtherChannel {
    config: NodeConfig,
    channel: ChannelId,
    gameplay_chain: Vec<CertificateDer<'static>>,
    gameplay_key: PrivateKeyDer<'static>,
    coins: std::sync::Mutex<Option<CoinClient>>,
}

impl FurtherChannel {
    pub(super) fn gameplay_chain(&self) -> &[CertificateDer<'static>] {
        &self.gameplay_chain
    }
}

/// One Channel as the boot sees it. The first is the node's own configuration.
pub(super) struct ChannelPart<'a> {
    pub(super) config: &'a NodeConfig,
    pub(super) channel: ChannelId,
    pub(super) gameplay_chain: &'a [CertificateDer<'static>],
    pub(super) gameplay_key: &'a PrivateKeyDer<'static>,
}

pub(super) fn parts(material: &Material) -> Vec<ChannelPart<'_>> {
    std::iter::once(ChannelPart {
        config: &material.config,
        channel: material.channel,
        gameplay_chain: &material.gameplay_chain,
        gameplay_key: &material.gameplay_key,
    })
    .chain(material.further.iter().map(|further| ChannelPart {
        config: &further.config,
        channel: further.channel,
        gameplay_chain: &further.gameplay_chain,
        gameplay_key: &further.gameplay_key,
    }))
    .collect()
}

/// Reads one further Channel. A certificate of its own is never a Platform client identity.
pub(super) fn load(
    config: &NodeConfig,
    channel: &FurtherChannelConfig,
    shared: (&[CertificateDer<'static>], &PrivateKeyDer<'static>),
    client_leaves: &[&CertificateDer<'static>],
    owner: u32,
) -> Result<FurtherChannel, BootError> {
    const CERT: &str = "channels.certificate_chain_file";
    const KEY: &str = "channels.private_key_file";
    let id = super::super::uuid_bytes(&channel.channel_id)
        .and_then(|id| ChannelId::decode(&id).ok())
        .ok_or_else(|| invalid("channels.channel_id"))?;
    let (gameplay_chain, gameplay_key) =
        match (&channel.certificate_chain_file, &channel.private_key_file) {
            (Some(chain), Some(key)) => {
                let pair = listener_pair((CERT, chain), (KEY, key), owner)?;
                let leaves: Vec<_> = client_leaves
                    .iter()
                    .map(|leaf| std::slice::from_ref(*leaf))
                    .collect();
                if certificate_key_conflicts(&pair.0, &leaves) {
                    return Err(invalid(CERT));
                }
                pair
            }
            _ => (shared.0.to_vec(), shared.1.clone_key()),
        };
    Ok(FurtherChannel {
        config: config.for_channel(channel),
        channel: id,
        gameplay_chain,
        gameplay_key,
        // The coin worker serves the World, so only the gameplay client of the pair is kept.
        coins: std::sync::Mutex::new(
            CoinClient::configured_pair()
                .map_err(|_| BootError::Serve)?
                .map(|[gameplay, _]| gameplay),
        ),
    })
}

/// The gameplay coin client of every further Channel, in order.
pub(super) fn take_coins(material: &Material) -> Result<Vec<Option<CoinClient>>, BootError> {
    material
        .further
        .iter()
        .map(|further| Ok(further.coins.lock().map_err(|_| BootError::Serve)?.take()))
        .collect()
}

/// The configured cast capacity is the node's, so the Channels share it.
pub(super) fn share_cast(
    cast: Option<crate::gameplay_transport::cast::CastRuntimeConfig>,
    channels: usize,
) -> Vec<Option<crate::gameplay_transport::cast::CastRuntimeConfig>> {
    (0..channels)
        .map(|_| {
            cast.as_ref()
                .map(|cast| crate::gameplay_transport::cast::CastRuntimeConfig {
                    access: std::sync::Arc::clone(&cast.access),
                    node_capacity: (cast.node_capacity / channels).max(1),
                })
        })
        .collect()
}

pub(super) type Withdrawn = (
    Result<AdmissionAuthorityPublicationV1, BootError>,
    Result<(), BootError>,
);

/// Withdraws every given Channel at once, so they share one budget.
pub(super) async fn withdraw<'a>(
    channels: impl Iterator<Item = &'a BootReadiness<'a>>,
    budget: tokio::time::Instant,
) -> Vec<Withdrawn> {
    let mut results = Vec::new();
    let mut pending: Vec<_> = channels
        .enumerate()
        .map(|(index, channel)| {
            results.push(None);
            Box::pin(async move { (index, channel.withdraw(budget).await) })
        })
        .collect();
    poll_fn(|context| {
        pending.retain_mut(|withdrawal| match withdrawal.as_mut().poll(context) {
            Poll::Ready((index, result)) => {
                results[index] = Some(result);
                false
            }
            Poll::Pending => true,
        });
        if pending.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    results.into_iter().flatten().collect()
}

/// Runs the same loop of every Channel until the last one ends.
pub(super) async fn every<F: Future<Output = ()>>(mut loops: Vec<std::pin::Pin<Box<F>>>) {
    poll_fn(|context| {
        loops.retain_mut(|channel| channel.as_mut().poll(context).is_pending());
        if loops.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

/// The gameplay loops of the Channels. A loop that ended is never polled again.
pub(super) struct GameplayLoops<F> {
    loops: Vec<Option<std::pin::Pin<Box<F>>>>,
}

impl<E, F: Future<Output = Result<(), E>>> GameplayLoops<F> {
    pub(super) fn new(loops: Vec<std::pin::Pin<Box<F>>>) -> Self {
        Self {
            loops: loops.into_iter().map(Some).collect(),
        }
    }

    pub(super) fn ended(&self, channel: usize) -> bool {
        self.loops.get(channel).is_none_or(Option::is_none)
    }

    pub(super) fn all_ended(&self) -> bool {
        self.loops.iter().all(Option::is_none)
    }

    /// Polls every loop that still runs. `true` when one of them ended now; the first error stays.
    pub(super) fn drive(
        &mut self,
        context: &mut std::task::Context<'_>,
        error: &mut Option<E>,
    ) -> bool {
        let mut ended = false;
        for slot in &mut self.loops {
            if let Some(gameplay) = slot
                && let Poll::Ready(result) = gameplay.as_mut().poll(context)
            {
                *slot = None;
                ended = true;
                if error.is_none() {
                    *error = result.err();
                }
            }
        }
        ended
    }

    /// Runs what is left to its end.
    pub(super) async fn finish(&mut self) {
        poll_fn(|context| {
            self.drive(context, &mut None);
            if self.all_ended() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    /// The Channels whose position flush is still owed: neither flushed nor ended.
    pub(super) fn flushed(&self, done: &[bool]) -> bool {
        done.iter()
            .enumerate()
            .all(|(channel, done)| *done || self.ended(channel))
    }
}

#[cfg(test)]
#[path = "channel_set_tests.rs"]
mod tests;
