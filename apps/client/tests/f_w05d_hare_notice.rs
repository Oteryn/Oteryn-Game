use oteryn_client::play::{PlayView, play_channel};
use oteryn_protocol_oteryn::zones_nologout::decode_server_message;
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, SessionEvent};

#[test]
fn f_w05d_hare_advance_banner_is_visible_until_a_new_play_view()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _, outbox) = play_channel();
    let mut current = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
    assert_eq!(current.server_message_status(), None);

    // Raid advance wire payload from the Kazordoon Hare announcement.
    // https://tibia.fandom.com/wiki/Kazordoon_Raids#The_Halloween_Hare
    let message = decode_server_message(b"\x22\x22Beware, beware the halloween hare.")
        .map_err(|error| format!("decode Hare advance: {error:?}"))?;
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: message,
    })]);
    assert_eq!(current.tick(&link), Ok(()));
    assert_eq!(
        current.server_message_status().as_deref(),
        Some("Advance: Beware, beware the halloween hare.")
    );
    assert_eq!(current.server_messages().count(), 1);

    let (next_link, _, _next_outbox) = play_channel();
    let mut next = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
    assert_eq!(next.tick(&next_link), Ok(()));
    assert_eq!(next.server_message_status(), None);
    assert_eq!(next.server_messages().count(), 0);
    Ok(())
}
