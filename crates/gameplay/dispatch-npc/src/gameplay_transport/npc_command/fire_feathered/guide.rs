//! Read the current World before taking the conversation lock. The normal
//! dialogue selector still requires a live, focused Guide at reply time.
use super::{NpcHost, NpcOwner, NpcTalkIntent};
use oteryn_gameplay_world_change::counter::CounterKind;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    topic: String,
    guides: Vec<String>,
    replies: [String; 3],
}

#[allow(
    clippy::expect_used,
    reason = "malformed embedded dialogue is a build defect"
)]
static STATUS: LazyLock<Status> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/npcs/fire-feathered-guides.json"
    ))
    .expect("invalid Guide status dialogue")
});

pub(super) fn is_guide(npc: &str) -> bool {
    STATUS.guides.iter().any(|key| key == npc)
}

pub(in super::super) async fn reply<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    intent: &NpcTalkIntent,
) -> Option<&'static str> {
    if !intent.text.trim().eq_ignore_ascii_case(&STATUS.topic) {
        return None;
    }
    let day = admission
        .root
        .world_changes(admission.world_id, admission.reset_epoch)
        .await
        .ok()??;
    let stage = day.counter_stages[CounterKind::FireFeathered.index()];
    STATUS
        .replies
        .get(usize::from(stage.checked_sub(1)?))
        .map(String::as_str)
}
