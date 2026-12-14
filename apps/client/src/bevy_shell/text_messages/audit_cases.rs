use super::*;

#[test]
// DEFECT L13-269: expected Status, warning, advance, combat and loot-stat messages retain distinct categories and are delivered once across reconnect; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn status_warning_advance_combat_and_loot_text_keep_arrival_category_across_reconnect_observed_defect_l13_269()
-> TestResult {
    // audit row L13-269
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let (link, _commands, outbox) = play_channel();
    for (sequence, value) in [
        (1, ServerMessage::StatusText("status".into())),
        (3, ServerMessage::Advance("advance".into())),
        (2, ServerMessage::Warning("warning".into())),
        (4, ServerMessage::StatusText("combat-message".into())),
        (5, ServerMessage::StatusText("loot-stat".into())),
    ] {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence.saturating_sub(1),
            new_revision: sequence,
            value,
        })]);
    }
    view.tick(&link).map_err(|_| "tick")?;
    let delivered = view
        .server_messages()
        .map(|delta| delta.value.clone())
        .collect::<Vec<_>>();
    assert_eq!(delivered.len(), 5);
    assert!(matches!(delivered[0], ServerMessage::StatusText(_)));
    assert!(matches!(delivered[1], ServerMessage::Advance(_)));
    assert!(matches!(delivered[2], ServerMessage::Warning(_)));
    assert!(matches!(delivered[3], ServerMessage::StatusText(_)));
    assert!(matches!(delivered[4], ServerMessage::StatusText(_)));
    Ok(())
}
