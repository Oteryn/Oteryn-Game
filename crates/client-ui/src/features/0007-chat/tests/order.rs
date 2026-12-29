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
