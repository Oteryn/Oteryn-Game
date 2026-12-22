//! Saved and copied reports carry measurements only, with correct shares and English labels.
use super::{Panel, Tool, panel_text, session_text};

#[test]
fn saved_session_report_leaves_out_window_feedback() {
    for tool in [Tool::Session, Tool::Loot, Tool::Supply] {
        let panel = Panel {
            selected: true,
            tool,
            feedback: Some("Saving hunt report"),
            ..Default::default()
        };
        assert!(!session_text(&panel).contains("Saving hunt report"));
        assert!(!panel_text(&panel).contains("Saving hunt report"));
    }
}

#[test]
fn damage_type_shares_are_of_damage_dealt() {
    let mut panel = Panel {
        selected: true,
        damage: 30,
        healing: 70,
        ..Default::default()
    };
    panel.impact_types.insert(1, 30);
    let text = super::view::impact_text(&panel, 60);
    assert!(text.contains("100.00%"), "{text}");
    assert!(text.contains("Highest hit: 0"), "{text}");
    assert!(text.contains("Highest heal: 0"), "{text}");
}
