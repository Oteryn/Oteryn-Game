use oteryn_client::play::{PlayView, UiSound, play_channel};
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, ChatLine, SessionEvent};
fn delta<T>(value: T) -> AppliedDelta<T> {
    AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value,
    }
}
#[test]
fn confirmed_ui_events_reach_filtered_native_audio_queue() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let events = || {
        vec![
            SessionEvent::ChatLine(delta(ChatLine::Party {
                speaker_name: "Leader".into(),
                text: "Ready".into(),
            })),
            SessionEvent::ChatLine(delta(ChatLine::Private {
                speaker_name: "Friend".into(),
                text: "Hello".into(),
            })),
            SessionEvent::OpenContainer(delta(Default::default())),
            SessionEvent::VipPresence(delta(oteryn_protocol_oteryn::vip_presence::PresenceBatch {
                entries: vec![oteryn_protocol_oteryn::vip_presence::PresenceEntry {
                    channel: None,
                    entry: 1,
                    name: "Friend".into(),
                    status: oteryn_protocol_oteryn::vip_presence::Status::Online,
                    announce: true,
                    confirmed_for_ms: 10_000,
                }],
            })),
        ]
    };
    outbox.push(events());
    assert!(view.tick(&link).is_ok());
    assert_eq!(
        view.take_ui_sounds(),
        vec![
            UiSound::Party,
            UiSound::PrivateWithoutTab,
            UiSound::Interaction,
            UiSound::Vip
        ]
    );
    assert!(view.take_ui_sounds().is_empty());
    let mut preferences = view.preferences().clone();
    preferences.audio.ui_sounds = [false; 4];
    view.set_preferences(preferences)?;
    outbox.push(events());
    assert!(view.tick(&link).is_ok());
    assert!(view.take_ui_sounds().is_empty());
    Ok(())
}

#[test]
fn channel_switches_filter_confirmed_messages_before_native_playback()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let events = || {
        vec![
            SessionEvent::ChatLine(delta(ChatLine::Room {
                room: oteryn_session::ChatRoom::World,
                speaker_name: "Friend".into(),
                text: "Hello".into(),
            })),
            SessionEvent::ServerMessage(delta(oteryn_session::ServerMessage::StatusText(
                "Ready".into(),
            ))),
            SessionEvent::ChatLine(delta(ChatLine::Party {
                speaker_name: "Leader".into(),
                text: "Hello".into(),
            })),
            SessionEvent::ChatLine(delta(ChatLine::Private {
                speaker_name: "Friend".into(),
                text: "Hello".into(),
            })),
        ]
    };
    let mut prefs = view.preferences().clone();
    prefs.audio.global = false;
    prefs.audio.private_without_tab = false;
    view.set_preferences(prefs.clone())?;
    outbox.push(events());
    assert!(view.tick(&link).is_ok());
    assert_eq!(view.take_ui_sounds(), [UiSound::System, UiSound::Party]);
    prefs.audio.system = false;
    prefs.audio.party_messages = false;
    prefs.audio.global = true;
    view.set_preferences(prefs)?;
    outbox.push(events());
    assert!(view.tick(&link).is_ok());
    assert_eq!(view.take_ui_sounds(), [UiSound::Chat]);
    Ok(())
}

#[test]
fn a_friend_who_leaves_and_an_advance_have_their_own_sounds()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::vip_presence::{PresenceBatch, PresenceEntry, Status};
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let friend = |status| {
        SessionEvent::VipPresence(delta(PresenceBatch {
            entries: vec![PresenceEntry {
                channel: None,
                entry: 1,
                name: "Friend".into(),
                status,
                announce: true,
                confirmed_for_ms: 10_000,
            }],
        }))
    };
    outbox.push(vec![
        friend(Status::Online),
        friend(Status::Offline),
        SessionEvent::ServerMessage(delta(oteryn_session::ServerMessage::Advance(
            "You advanced from level 8 to level 9.".into(),
        ))),
    ]);
    assert!(view.tick(&link).is_ok());
    let heard = view.take_ui_sounds();
    assert_eq!(heard, [UiSound::Vip, UiSound::VipLeft, UiSound::Advance]);
    assert_eq!(
        heard
            .into_iter()
            .map(UiSound::recording)
            .collect::<Vec<_>>(),
        [2807, 2806, 2772]
    );
    Ok(())
}
