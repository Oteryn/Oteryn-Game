//! How long a speech frame of a live session stays over the map.
use super::*;

const SPOT: ActorPosition = ActorPosition {
    x: 101,
    y: 100,
    floor: 7,
};

fn advance(app: &mut App, millis: u64) {
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_millis(millis));
    app.update();
}

fn shown(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    world
        .query_filtered::<&Text2d, Without<crate::bevy_shell::text_outline::Outline>>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect()
}

fn say(server: &mut Server, base: u64, mode: ChatSpeechMode, text: &str) -> TestResult {
    let line = chat::encode_chat_line(&ChatLine::Local {
        speaker: ChatSpeaker {
            identity: [2; 16],
            generation: NonZeroU64::MIN,
        },
        speaker_name: "Ally".into(),
        mode,
        text: text.into(),
        position: SPOT,
    })
    .map_err(|error| format!("{error:?}"))?;
    server.push(
        chat::STATE_DOMAIN_CHAT,
        base,
        chat::DELTA_TYPE_CHAT_LINE_V1,
        &line,
    )
}

/// OTClient's `StaticText`: 60 ms for each character, at least three seconds, twice that for a
/// yell, and each message of one text goes after its own time.
#[test]
fn a_speech_frame_is_over_the_map_for_its_time_and_no_longer() -> TestResult {
    scenario(|| {
        let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
        let (play, mut server) = Server::admit(
            &[6, chat::CAPABILITY_CHAT_V1],
            &[DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision: 0,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &rooms,
            }],
        )?;
        let (mut app, _) = bubble_app()?;
        app.world_mut().non_send_mut::<HostOwner>().play = Some(play);
        let end = Instant::now() + Duration::from_secs(30);
        while !app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .is_some_and(|play| play.link.chat_panel().selected)
        {
            if Instant::now() >= end {
                return Err("the chat did not open".into());
            }
            std::thread::yield_now();
        }
        // Speech is what arrives after the map opened.
        app.update();

        let long = "x".repeat(100);
        for (base, (mode, verb, text, lifetime)) in (0_u64..).zip([
            (ChatSpeechMode::Say, "says", "hi", 3000),
            (ChatSpeechMode::Say, "says", long.as_str(), 6000),
            (ChatSpeechMode::Whisper, "whispers", "psst", 3000),
            (ChatSpeechMode::Yell, "yells", "HELP", 6000),
        ]) {
            say(&mut server, base, mode, text)?;
            let wording = format!("Ally {verb}:\n{text}");
            bubble(&mut app, &wording)?;
            advance(&mut app, lifetime - 1);
            assert_eq!(shown(&mut app), [wording.as_str()], "before {lifetime} ms");
            advance(&mut app, 1);
            assert!(
                shown(&mut app).is_empty(),
                "{wording:?} is still drawn after {lifetime} ms"
            );
        }

        // The second message keeps the text open, not the first message.
        say(&mut server, 4, ChatSpeechMode::Say, "one")?;
        bubble(&mut app, "Ally says:\none")?;
        advance(&mut app, 2000);
        say(&mut server, 5, ChatSpeechMode::Say, "two")?;
        bubble(&mut app, "Ally says:\none\ntwo")?;
        advance(&mut app, 999);
        assert_eq!(shown(&mut app), ["Ally says:\none\ntwo"]);
        advance(&mut app, 1);
        assert_eq!(shown(&mut app), ["Ally says:\ntwo"]);
        advance(&mut app, 1999);
        assert_eq!(shown(&mut app), ["Ally says:\ntwo"]);
        advance(&mut app, 1);
        assert!(shown(&mut app).is_empty());
        Ok(())
    })
}
