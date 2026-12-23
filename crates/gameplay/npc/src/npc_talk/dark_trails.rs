//! Closed admission for every NPC selected by the Dark Trails caller.
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::ordinary;

pub(super) const TEXT: &str =
    include_str!("../../../../../content/dialogues/quests/dark-trails.json");

#[derive(Deserialize)]
struct Document {
    replies: BTreeMap<String, Reply>,
}
#[derive(Deserialize)]
struct Reply {
    lines: Vec<String>,
}

pub(super) fn messages(npc: &str) -> Option<(String, String)> {
    // Crystal201189f setMessage lines; the ghost's conditional greeting is
    // selected by dispatch, so admission opens with its literal fallback.
    let source = ordinary::row(npc)?.dark_trails.as_ref()?;
    if let Some(greet) = &source.greet {
        return Some((greet.clone(), DEFAULT_FAREWELL.into()));
    }
    let greet = source.greet_reply.as_deref()?;
    static DATA: OnceLock<Option<Document>> = OnceLock::new();
    let data = DATA
        .get_or_init(|| serde_json::from_str(TEXT).ok())
        .as_ref()?;
    let line = |key: &str| {
        let reply = data.replies.get(&format!("source-only:{key}"))?;
        (reply.lines.len() == 1).then(|| reply.lines[0].clone())
    };
    Some((
        line(greet)?,
        match source.farewell_reply.as_deref() {
            Some(key) => line(key)?,
            None => DEFAULT_FAREWELL.into(),
        },
    ))
}

// Crystal201189f data/npclib/npc_system/npc_handler.lua:82,90.
const DEFAULT_FAREWELL: &str = "Good bye, |PLAYERNAME|.";
pub(super) const WALKAWAY: &str = "Good bye.";
