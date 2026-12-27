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

fn parse(text: &str) -> Option<Document> {
    serde_json::from_str(text).ok()
}

fn document() -> Option<&'static Document> {
    static DATA: OnceLock<Option<Document>> = OnceLock::new();
    DATA.get_or_init(|| parse(TEXT)).as_ref()
}

pub(super) fn check() -> Result<(), &'static str> {
    document().map(|_| ()).ok_or("dark-trails.json is invalid")
}

pub(super) fn messages(npc: &str) -> Option<(String, String)> {
    // Crystal201189f setMessage lines; the ghost's conditional greeting is
    // selected by dispatch, so admission opens with its literal fallback.
    let source = ordinary::row(npc)?.dark_trails.as_ref()?;
    if let Some(greet) = &source.greet {
        return Some((greet.clone(), DEFAULT_FAREWELL.into()));
    }
    let greet = source.greet_reply.as_deref()?;
    let data = document()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_document_is_refused() {
        assert_eq!(check(), Ok(()));
        assert!(parse("{").is_none());
        assert!(parse("{}").is_none());
    }
}
