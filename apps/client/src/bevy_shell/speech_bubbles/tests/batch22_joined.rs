//! Many lines of one speaker on one tile: one text over the map with the last ten of them.
use super::*;

/// A text holds at most this many lines.
const KEPT: u64 = 10;

/// The text over the speaker with the lines of these numbers, the oldest at the top.
fn wording(numbers: std::ops::Range<u64>) -> String {
    numbers.fold("Ally says:".to_owned(), |text, number| {
        format!("{text}\nline {number}")
    })
}

#[test]
fn lines_of_one_speaker_join_and_the_eleventh_drops_the_oldest() -> TestResult {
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
        let end = Instant::now() + Duration::from_secs(5);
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

        for number in 0..KEPT + 2 {
            let line = chat::encode_chat_line(&ChatLine::Local {
                speaker: ChatSpeaker {
                    identity: [2; 16],
                    generation: NonZeroU64::MIN,
                },
                speaker_name: "Ally".into(),
                mode: ChatSpeechMode::Say,
                text: format!("line {number}"),
                position: ActorPosition {
                    x: 101,
                    y: 100,
                    floor: 7,
                },
            })
            .map_err(|error| format!("{error:?}"))?;
            server.push(
                chat::STATE_DOMAIN_CHAT,
                number,
                chat::DELTA_TYPE_CHAT_LINE_V1,
                &line,
            )?;
            let said = number + 1;
            bubble(&mut app, &wording(said.saturating_sub(KEPT)..said))?;
        }
        Ok(())
    })
}
