//! Optional regional-edge latency for the authenticated character selector.
use crate::character_selection::CharacterRow;
use oteryn_foundation::CancellationToken;
use oteryn_platform_client::{
    PlatformClient,
    channel_probe::{ChannelProbe, PROBE_REFRESH_INTERVAL, measure, probe_client},
    native_login::parse_uuid_v7,
};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, OnceLock};
use tokio::task::JoinSet;
use url::Url;

#[derive(Default)]
pub(super) struct Cache {
    last_attempt: Option<std::time::Instant>,
    measurements: BTreeMap<String, Arc<OnceLock<u32>>>,
}

impl Cache {
    // A user-triggered directory refresh may reopen the picker within the same login.
    // Reuse only results for channels still in that account's directory.
    fn bind(&mut self, rows: &mut [CharacterRow], now: std::time::Instant) -> bool {
        let eligible = rows
            .iter()
            .any(|row| row.available && !row.channels.is_empty());
        let due = eligible
            && self
                .last_attempt
                .is_none_or(|last| now.duration_since(last) >= PROBE_REFRESH_INTERVAL);
        if due {
            self.last_attempt = Some(now);
            self.measurements.clear();
        }
        let mut current = BTreeMap::<String, Arc<OnceLock<u32>>>::new();
        for channel in rows.iter_mut().flat_map(|row| &mut row.channels) {
            channel.ping = current
                .entry(channel.id.clone())
                .or_insert_with(|| self.measurements.remove(&channel.id).unwrap_or_default())
                .clone();
        }
        self.measurements = current;
        due
    }

    pub(super) async fn select(
        &mut self,
        platform: &PlatformClient,
        rows: &mut [CharacterRow],
        config: &super::NativeLoginConfig,
        preselect: &str,
        cancellation: CancellationToken,
    ) -> Result<crate::character_selection::SelectionAction, crate::GameplayEntryError> {
        let due = self.bind(rows, std::time::Instant::now());
        let selector = config.select_character.clone();
        let preselect = preselect.to_owned();
        let cancel = cancellation.clone();
        let shown = rows.to_vec();
        let mut selection =
            tokio::task::spawn_blocking(move || selector(&shown, &preselect, cancel));
        // The picker opens immediately. Closing it drops any outstanding edge requests.
        let action = tokio::select! {
            biased;
            result = &mut selection => result,
            () = refresh(platform, rows, cancellation), if due => selection.await,
        };
        action.map_err(super::retry_login)
    }
}

async fn refresh(platform: &PlatformClient, rows: &[CharacterRow], cancel: CancellationToken) {
    if !rows
        .iter()
        .any(|row| row.available && !row.channels.is_empty())
    {
        return;
    }
    let Ok(list) = platform.fetch_channel_probes(cancel.clone()).await else {
        return;
    };
    // This HTTP client has no account token, ticket, cookies, or redirect following.
    let Ok(client) = probe_client() else { return };
    tokio::select! {
        biased;
        () = cancel.cancelled() => {},
        () = sample(rows, &list.probes, |url| {
            let client = client.clone();
            async move { measure(&client, &url).await }
        }) => {},
    }
}

async fn sample<F, S>(rows: &[CharacterRow], probes: &[ChannelProbe], measure: F)
where
    F: Fn(Url) -> S,
    S: Future<Output = Option<u32>> + Send + 'static,
{
    let mut edges: BTreeMap<Url, Vec<Arc<OnceLock<u32>>>> = BTreeMap::new();
    for channel in rows
        .iter()
        .filter(|row| row.available)
        .flat_map(|row| &row.channels)
    {
        let Some(id) = parse_uuid_v7(&channel.id) else {
            continue;
        };
        if let Some(probe) = probes.iter().find(|probe| probe.channel_id == id) {
            edges
                .entry(probe.probe_url.clone())
                .or_default()
                .push(channel.ping.clone());
        }
    }
    // Probe each distinct eligible edge once. Slow edges do not hold up faster ones.
    let mut tasks = JoinSet::new();
    for (url, channels) in edges {
        if tasks.len() == 4 {
            tasks.join_next().await;
        }
        let measurement = measure(url);
        tasks.spawn(async move {
            if let Some(ms) = measurement.await {
                for channel in channels {
                    let _ = channel.set(ms);
                }
            }
        });
    }
    while tasks.join_next().await.is_some() {}
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::character_selection::ChannelChoice;
    use oteryn_platform_client::native_login::{CharacterAvailability, OwnerCharacter};
    use oteryn_platform_contracts::DirectoryPvpType;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn row(available: bool, ids: &[u8]) -> CharacterRow {
        CharacterRow {
            available,
            world_name: "Test".into(),
            character: OwnerCharacter {
                level: None,
                vocation: None,
                character_id: "owner".into(),
                world_id: "world".into(),
                name: "Ari".into(),
                availability: CharacterAvailability::Available,
            },
            channels: ids
                .iter()
                .map(|id| ChannelChoice {
                    id: format!("019a5f4a-4000-7000-8000-{id:012x}"),
                    name: "Test".into(),
                    region: "EU".into(),
                    pvp_type: DirectoryPvpType::OptionalPvp,
                    ping: Default::default(),
                })
                .collect(),
        }
    }

    #[test]
    fn reopening_reuses_the_measurement_until_the_refresh_interval_expires()
    -> Result<(), Box<dyn std::error::Error>> {
        let start = std::time::Instant::now();
        let mut cache = Cache::default();
        let mut rows = [row(true, &[1, 2]), row(true, &[1])];
        assert!(cache.bind(&mut rows, start));
        rows[0].channels[0]
            .ping
            .set(23)
            .map_err(|_| "ping already measured")?;
        assert_eq!(rows[1].channels[0].ping_ms(), Some(23));
        let mut fresh_rows = [row(true, &[1, 3])];
        assert!(!cache.bind(&mut fresh_rows, start + std::time::Duration::from_secs(29)));
        assert_eq!(fresh_rows[0].channels[0].ping_ms(), Some(23));
        assert_eq!(fresh_rows[0].channels[1].ping_ms(), None);
        assert!(cache.bind(&mut fresh_rows, start + PROBE_REFRESH_INTERVAL));
        assert_eq!(fresh_rows[0].channels[0].ping_ms(), None);
        Ok(())
    }

    #[tokio::test]
    async fn publishes_one_measurement_per_eligible_edge_to_its_channels_only()
    -> Result<(), Box<dyn std::error::Error>> {
        let rows = [row(true, &[1, 2, 3, 4, 5]), row(false, &[6])];
        let mut probes = Vec::new();
        for (index, edge) in ["a", "a", "b", "slow"].into_iter().enumerate() {
            probes.push(ChannelProbe {
                channel_id: parse_uuid_v7(&rows[0].channels[index].id).ok_or("channel id")?,
                probe_url: format!("https://{edge}.example.invalid/ping").parse()?,
            });
        }
        let mut unavailable = probes[0].clone();
        unavailable.channel_id = parse_uuid_v7(&rows[1].channels[0].id).ok_or("channel id")?;
        unavailable.probe_url = "https://not-owned.example.invalid/ping".parse()?;
        probes.push(unavailable);
        let requests = AtomicUsize::new(0);
        let unexpected = AtomicUsize::new(0);
        sample(&rows, &probes, |url| {
            requests.fetch_add(1, Ordering::SeqCst);
            let reply = match url.host_str() {
                Some("a.example.invalid") => Some(24),
                Some("b.example.invalid") => Some(61),
                Some("slow.example.invalid") => None,
                _ => {
                    unexpected.fetch_add(1, Ordering::SeqCst);
                    None
                }
            };
            async move { reply }
        })
        .await;
        assert_eq!(requests.load(Ordering::SeqCst), 3);
        assert_eq!(unexpected.load(Ordering::SeqCst), 0);
        assert_eq!(
            rows[0]
                .channels
                .iter()
                .map(ChannelChoice::ping_ms)
                .collect::<Vec<_>>(),
            [Some(24), Some(24), Some(61), None, None]
        );
        assert_eq!(rows[1].channels[0].ping_ms(), None);
        Ok(())
    }
}
