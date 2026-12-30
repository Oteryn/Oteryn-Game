//! What the mock Platform holds and how it answers.
use super::coins;
use oteryn_platform_client::native_login::bazaar::{BazaarRequest, OperationReceipt};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Authority {
    pub coins: Option<coins::CoinAuthority>,
    pub coin_wallets_by_grant: BTreeMap<u32, coins::CoinAuthority>,
    pub premium_reply: Option<serde_json::Value>,
    pub premium_http_status: Option<u16>,
    pub commands: BTreeMap<String, (BazaarRequest, OperationReceipt)>,
    pub requests: Vec<String>,
    pub effects: u32,
    pub fail_after_commit: bool,
    pub bazaar_post_failure: Option<u16>,
    pub hold_coin_response: Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
    pub coin_post_failure: Option<u16>,
    pub oauth_exchanges: u32,
    pub pending_first: bool,
    pub paginate: bool,
    pub fail_pages: bool,
    pub status_failure: Option<u16>,
    pub held_bazaar_status: Option<String>,
    pub status_barrier: Option<Arc<tokio::sync::Barrier>>,
    pub offline: bool,
    pub lease_active: bool,
    pub in_guild: bool,
    pub has_house: bool,
    pub market: bool,
    pub cooldown: bool,
    pub second_character: bool,
}
