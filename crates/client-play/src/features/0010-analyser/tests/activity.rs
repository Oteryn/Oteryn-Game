use super::*;

#[test]
fn analyser_dedicated_activity_views_chart_confirmed_wire_facts()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    // Damage 120 (fire), healing 60, decoded through the session's production codec.
    let mut facts = oteryn_client_runtime::analyser::decode_analyser_facts(&[
        10, 8, 34, 6, 8, 1, 16, 120, 24, 2, 10, 6, 34, 4, 8, 2, 16, 60,
    ])
    .map_err(|_| "analyser facts")?;
    facts.push(AnalyserFact::Kill { race: None });
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 1,
        new_revision: 2,
        value: facts,
    })]);
    for (key, total, rate, peak) in [
        ("hunting", "Kills: 1", "Kills/h:", "peak 1"),
        ("damage", "Damage dealt: 120", "DPS:", "peak 120"),
        ("healing", "Healing: 60", "HPS:", "peak 60"),
    ] {
        assert!(link.analyser_select(key));
        let text = link.analyser_text();
        for expected in [total, rate, peak, "Per minute"] {
            assert!(text.contains(expected), "{key} missing {expected}: {text}");
        }
    }
    assert!(!link.analyser_panel().open);
    outbox.logged_out();
    assert_eq!(link.analyser_panel().kills, 0);
    assert!(!link.analyser_panel().selected);
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_handoff_and_a_recovery_keep_the_remembered_analyser_settings()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    let saved = serde_json::json!({
        "targets": {}, "hidden": [], "impact_session": true, "input_session": false,
        "boss_name_order": true, "auto_track_value": 500, "tracked": [6, 7],
        "only_tracked": true, "supply_prices": {"8": 40},
        "loot_prices": {"6": ["Own", 25], "7": ["Market", null]},
    });
    link.analyser_restore_settings(saved.clone());
    assert_eq!(link.analyser_settings(), Some(saved.clone()));
    crate::play::mailbox::lock(&link.mailbox).reset_scope_state();
    assert_eq!(link.analyser_settings(), None);
    outbox.analyser_initialize(true);
    assert_eq!(link.analyser_settings(), Some(saved.clone()));
    oteryn_client_ui::analyser::protocol::recover(
        &mut crate::play::mailbox::lock(&link.mailbox).analyser,
    );
    assert_eq!(link.analyser_settings(), Some(saved));
    Ok(())
}

/// Entering a boss instance is no edit: the shell saves what it reads here for the next login.
#[cfg(bevy_shell)]
#[test]
fn a_handoff_keeps_the_trackers_of_the_player() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    link.quest_restore_tracker(true, true, true);
    link.imbue_tracker_toggle_group(2);
    link.cyclopedia_tracker_widget_toggle(true);
    while commands.try_recv().is_ok() {}
    crate::play::mailbox::lock(&link.mailbox).reset_scope_state();
    outbox.imbue_initialize(true);
    assert_eq!(link.quest_tracker_settings(), (true, true, true));
    assert_eq!(
        link.imbue_panel().tracker_hidden,
        [false, false, true, false]
    );
    let panel = link.cyclopedia_tracker_panel();
    assert!(panel.bosstiary_widget_open && !panel.bestiary_widget_open);
    link.cyclopedia_tracker_flush();
    assert!(
        commands.try_recv().is_err(),
        "the destination is not ready yet"
    );
    outbox.cyclopedia_tracker_initialize(true);
    link.cyclopedia_tracker_flush();
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    link.cyclopedia_tracker_flush();
    assert!(commands.try_recv().is_err());
    Ok(())
}

/// One number that is no item makes the server refuse the whole price list of the party.
#[cfg(bevy_shell)]
#[test]
fn a_price_is_kept_only_for_an_item_the_analyser_has_seen() {
    let (link, _commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    let mut item = crate::play::mailbox::lock(&outbox.0);
    item.analyser.loot.insert(3031, Default::default());
    drop(item);
    let tool = oteryn_client_ui::analyser::Tool::Loot;
    assert!(!link.analyser_item_price_for(tool, "99999999", "5"));
    let refused = crate::play::mailbox::lock(&outbox.0)
        .analyser
        .feedback
        .take();
    assert!(refused.is_some(), "the player is told why");
    assert!(link.analyser_item_price_for(tool, "3031", "5"));
}
