//! Core part of `gameplay_transport::task_board::soulseals`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Clone)]
pub struct Quote {
    pub token: [u8; 16],
    pub expires: u64,
    pub fence: CurrentCharacterItemFence,
    pub content: [u8; 32],
}

#[derive(Default)]
pub struct Quotes(Mutex<BTreeMap<[u8; 16], Quote>>);

impl Quotes {
    pub fn revoke(&self, key: [u8; 16]) -> Result<(), ()> {
        self.0.lock().map_err(|_| ())?.remove(&key);
        Ok(())
    }
    pub fn issue(&self, key: [u8; 16], quote: Quote, now: u64) -> Result<(), ()> {
        let mut quotes = self.0.lock().map_err(|_| ())?;
        quotes.retain(|_, q| q.expires > now);
        if !quotes.contains_key(&key) && quotes.len() >= 4096 {
            return Err(());
        }
        quotes.insert(key, quote);
        Ok(())
    }
    pub fn consume(
        &self,
        key: [u8; 16],
        token: [u8; 16],
        fence: CurrentCharacterItemFence,
        content: [u8; 32],
        now: u64,
    ) -> bool {
        self.0
            .lock()
            .ok()
            .and_then(|mut q| q.remove(&key))
            .is_some_and(|q| {
                q.token == token && q.expires > now && q.fence == fence && q.content == content
            })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoulpitStations<'a> {
    pub leader: (i32, i32, i16),
    pub refusal: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SOULPIT_STATIONS: std::sync::LazyLock<SoulpitStations<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/encounters/soulpit-stations.json"
        ))
        .expect("invalid soulpit-stations content")
    });
