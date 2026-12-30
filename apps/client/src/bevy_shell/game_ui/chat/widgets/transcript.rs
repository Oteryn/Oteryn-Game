use super::*;
use oteryn_session::{ChatLine, ChatSpeaker};

/// The rows for a player who met no NPC.
#[cfg(test)]
pub(in crate::bevy_shell::game_ui::chat) fn transcript_rows(
    panel: &oteryn_client_ui::chat::ChatPanel,
) -> Vec<RenderedRow> {
    spoken_rows(panel, &[])
}

/// What an NPC of `npcs` says aloud, as the server sent it.
fn npc_words<'a>(line: &'a ChatLine, npcs: &[ChatSpeaker]) -> Option<&'a str> {
    match line {
        ChatLine::Local { speaker, text, .. } if npcs.contains(speaker) => Some(text),
        _ => None,
    }
}

/// The rows of the open tab. The words of `npcs` lose the braces of their keywords, which get
/// their own colour (`getHighlightedText` in OTClient's console.lua).
pub(in crate::bevy_shell::game_ui::chat) fn spoken_rows(
    panel: &oteryn_client_ui::chat::ChatPanel,
    npcs: &[ChatSpeaker],
) -> Vec<RenderedRow> {
    let view = panel.transcript_after_clear(panel.console.tab, panel.console.current.as_ref());
    let panel = &*view;
    let mut single = panel.clone();
    single.lines.clear();
    single.recipients.clear();
    single.console.metadata.forget_refusals();
    let font_px = panel.console.display.font_px;
    let plain = |text: String| RenderedRow {
        text,
        line: None,
        recipient: None,
        npc: None,
        notice: None,
        font_px,
    };
    single.console.npc_log.clear();
    single.console.show_server_messages = false;
    single.console.display.time = false;
    let prefix = oteryn_client_ui::chat::panel_text(&single);
    let header = oteryn_client_ui::tr!("Local Chat — Say / Whisper / Yell / Private\n");
    let heading = prefix.strip_prefix(header).unwrap_or(&prefix);
    let mut rows = Vec::new();
    if !heading.is_empty() {
        rows.push(plain(heading.to_owned()));
    }
    let console = &panel.console;
    if console.current == Some(oteryn_client_ui::chat::ChannelTab::Guild)
        && console.show_server_messages
        && console.shows_messages(console.tab)
        && let Some(notice) = oteryn_client_ui::chat_guild_room::motd_notice_text(panel)
    {
        rows.push(plain(format!("{notice}\n")));
    }
    let listed = |notice: oteryn_client_ui::chat::NoticeRow| {
        let mut row = plain(notice.text);
        row.notice = Some(notice.class);
        row
    };
    let first = rows.len();
    let mut notices = console
        .notice_rows(console.tab, console.current.as_ref())
        .into_iter()
        .peekable();
    for (index, line) in panel.lines.iter().enumerate().skip(
        panel
            .lines
            .len()
            .saturating_sub(usize::from(panel.console.presentation.limit)),
    ) {
        if panel.console.metadata.refused(index) {
            continue;
        }
        single.lines.clear();
        let words = npc_words(line, npcs).map(|source| {
            let (text, spans) = oteryn_client_ui::chat::npc_line(source);
            (source, text, spans)
        });
        let mut shown = line.clone();
        if let (ChatLine::Local { text, .. }, Some((_, words, _))) = (&mut shown, &words) {
            text.clone_from(words);
        }
        single.lines.push(shown);
        single.recipients.clear();
        single
            .recipients
            .push(panel.recipients.get(index).cloned().flatten());
        let rendered = oteryn_client_ui::chat::panel_text(&single);
        if let Some(text) = rendered
            .strip_prefix(&prefix)
            .filter(|text| !text.is_empty())
        {
            // Each entry is where it arrived, speech and notices alike.
            while let Some(notice) =
                notices.next_if(|notice| notice.after < console.metadata.order(index))
            {
                rows.push(listed(notice));
            }
            let text = format!(
                "{}{text}",
                panel.console.metadata.prefix(panel.console.display, index)
            );
            let npc = words.map(|(source, words, spans)| {
                // The words end the row, before its line break.
                let start = text.len().saturating_sub(words.len() + 1);
                NpcKeywords {
                    source: source.to_owned(),
                    own: false,
                    spans: spans
                        .into_iter()
                        .map(|range| range.start + start..range.end + start)
                        .collect(),
                }
            });
            rows.push(RenderedRow {
                text,
                recipient: single.recipients[0].clone(),
                line: Some(line.clone()),
                npc,
                notice: None,
                font_px,
            });
        }
    }
    rows.extend(notices.map(listed));
    // The history limit counts every entry (`MAX_LINES` in OTClient's console.lua).
    let excess = (rows.len() - first).saturating_sub(usize::from(console.presentation.limit));
    rows.drain(first..first + excess);
    if console.current == Some(oteryn_client_ui::chat::ChannelTab::Npc) {
        for entry in &console.npc_log {
            let time = console.display.timestamp(entry.received);
            let (text, spans) = oteryn_client_ui::chat::npc_entry(console, entry);
            let mut row = plain(format!("{time}{text}\n"));
            row.npc = Some(NpcKeywords {
                source: entry.text.clone(),
                own: entry.own,
                spans: spans
                    .into_iter()
                    .map(|range| range.start + time.len()..range.end + time.len())
                    .collect(),
            });
            rows.push(row);
        }
    }
    if rows.is_empty() {
        rows.push(plain(String::new()));
    }
    rows
}
