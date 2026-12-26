//! Core part of `gameplay_transport::npc_command::yeo`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::npc_trade::NpcTradeRequest;

#[derive(Clone, PartialEq, Eq)]
pub struct Source {
    pub context: (u64, u64, String),
    pub npc: EntityRef,
    pub epoch: u64,
    pub digest: [u8; 32],
}

#[derive(Clone)]
pub struct Pending {
    pub source: Source,
    pub fence: CurrentCharacterItemFence,
    pub opened: u64,
    pub request: Option<NpcTradeRequest>,
}

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    pub fn retain_yeo_request_for_test(
        &self,
        session: GameSessionId,
        request: NpcTradeRequest,
    ) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(pending) = sessions
            .get_mut(&session)
            .and_then(|state| state.yeo.as_mut())
        else {
            return false;
        };
        pending.request = Some(request);
        true
    }

    pub fn yeo_request_for_test(&self, session: GameSessionId) -> Option<NpcTradeRequest> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)?
            .yeo_last_request
            .clone()
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YeoBarter<'a> {
    pub topics: [&'a str; 5],
    pub success: &'a str,
    pub confirm: &'a str,
    pub prompt: &'a str,
    pub gold: &'a str,
    pub platinum: &'a str,
    pub crystal: &'a str,
    pub refusal: &'a str,
    pub timeout_us: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static YEO_BARTER: std::sync::LazyLock<YeoBarter<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/yeo-barter.json"
    ))
    .expect("invalid yeo-barter content")
});

#[test]
fn loads_yeo_barter() {
    assert!(!YEO_BARTER.prompt.is_empty());
}
