//! Read-only lines from the engaged player's admitted quest copy.
use super::*;
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Reminder {
    keyword: Option<String>,
    tracks: BTreeMap<String, i64>,
    line: String,
}

pub(super) fn reply<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    npc: &str,
    text: &str,
) -> Option<String> {
    type Book = BTreeMap<String, Vec<Reminder>>;
    static BOOK: LazyLock<Result<Book, serde_json::Error>> = LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/npcs/quest-reminders.json"
        ))
    });
    let rows = BOOK.as_ref().ok()?.get(npc)?;
    let chat = admission.host.chat();
    let greeting = chat.npc_talk()?.get(npc)?.matches_greeting(text);
    let name = chat.speaker_name(session)?;
    let sessions = admission.host.quest_sessions().lock().ok()?;
    let tracks = sessions.get(&session)?.copy.as_ref()?.tracks();
    let row = rows.iter().find(|row| {
        row.keyword
            .as_ref()
            .map_or(greeting, |word| word.eq_ignore_ascii_case(text.trim()))
            && row
                .tracks
                .iter()
                .all(|(key, value)| tracks.get(key).copied().unwrap_or_default() == *value)
    })?;
    Some(oteryn_gameplay_npc::quest_greetings::render_player_name(
        &row.line, &name,
    ))
}
