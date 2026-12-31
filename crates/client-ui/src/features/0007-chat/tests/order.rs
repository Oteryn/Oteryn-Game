//! The order of the entries in the console.
use super::*;

/// OTClient's console appends every line when it arrives, whatever its kind.
#[test]
fn speech_and_notices_read_in_arrival_order() {
    let line = |text: &str| ChatLine::Private {
        speaker_name: "Bryn".into(),
        text: text.into(),
    };
    let mut panel = ChatPanel::default();
    panel.console.display.time = false;
    for (index, text) in ["one", "two", "three"].into_iter().enumerate() {
        panel.lines.push(line(text));
        panel.console.metadata.received(&panel.lines[index], 1);
        panel
            .console
            .push_notice(NoticeClass::Status, &format!("after {text}"), 1);
    }
    panel.console.metadata.observe(&panel.lines, 2);
    let shown = panel_text(&panel);
    let order: Vec<_> = shown.lines().skip(1).collect();
    assert_eq!(
        order,
        [
            "Bryn: one",
            "after one",
            "Bryn: two",
            "after two",
            "Bryn: three",
            "after three"
        ]
    );
    // An open Server Log takes the notices; Local Chat keeps the talk.
    panel.console.channels.push(ChannelTab::ServerLog);
    let shown = panel_text(&panel);
    assert!(shown.contains("Bryn: three") && !shown.contains("after"));
    panel.console.current = Some(ChannelTab::ServerLog);
    assert_eq!(panel_text(&panel), "after one\nafter two\nafter three\n");
}

/// The session shows the log often before the events of its last lines come.
#[test]
fn a_log_seen_before_its_events_keeps_the_ignored_lines_and_the_order() {
    let line = |speaker: &str, text: &str| ChatLine::Private {
        speaker_name: speaker.into(),
        text: text.into(),
    };
    let mut panel = ChatPanel::default();
    panel.console.display.time = false;
    panel
        .console
        .communication
        .edit(CommunicationList::Ignore, "Ally", true);
    panel.lines = vec![line("Ally", "cheap gold"), line("Bob", "hello")];
    panel.console.metadata.observe(&panel.lines, 1);
    panel.console.judge_arrivals("Me");
    panel.console.metadata.received(&panel.lines[0], 1);
    panel.console.push_notice(NoticeClass::Status, "between", 1);
    panel.console.metadata.received(&panel.lines[1], 1);
    panel.console.judge_arrivals("Me");
    panel
        .console
        .communication
        .edit(CommunicationList::Ignore, "Ally", false);
    panel.lines.push(line("Ally", "sorry"));
    panel.console.metadata.observe(&panel.lines, 2);
    panel.console.judge_arrivals("Me");
    let refused: Vec<_> = (0..3)
        .map(|index| panel.console.metadata.refused(index))
        .collect();
    assert_eq!(refused, [true, false, false]);
    let shown = panel_text(&panel);
    let order: Vec<_> = shown.lines().skip(1).collect();
    assert_eq!(order, ["between", "Bob: hello", "Ally: sorry"]);
}
