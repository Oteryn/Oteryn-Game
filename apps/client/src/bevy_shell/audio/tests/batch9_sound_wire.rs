//! Sound frames of the server, through the whole session, to the output that plays them.
use super::*;
use crate::bevy_shell::{
    click_harness::{TestResult, scenario},
    game_ui::live_client_tests::Server,
    owner::ActivePlay,
};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    presentation::{self, ActorCooldowns},
};
use std::time::{Duration, Instant};

mod batch21_area_music;

const POSITION: oteryn_session::ActorPosition = oteryn_session::ActorPosition {
    x: 101,
    y: 100,
    floor: 7,
};

/// One client frame: the session's news, then the player of the sounds.
fn frame(
    play: &mut ActivePlay,
    player: &mut Player<Recording>,
    events: &Rc<RefCell<Vec<Event>>>,
) -> TestResult {
    play.view
        .tick(&play.link)
        .map_err(|error| format!("{error:?}"))?;
    player.poll(Some((1, &mut play.view)), true, |device| {
        events.borrow_mut().push(Event::Open(device.into()));
        Ok(Recording(events.clone()))
    });
    Ok(())
}

/// The cues the output was told to start, in order.
fn played(events: &Rc<RefCell<Vec<Event>>>) -> Vec<(u32, PresentationSource)> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            Event::Render(_, cues, _) => Some(cues),
            _ => None,
        })
        .flatten()
        .filter(|cue| !cue.ambient)
        .map(|cue| (cue.id, cue.source))
        .collect()
}

/// OTClient plays a sound message once, the primary sound before the secondary one.
#[test]
fn each_sound_frame_reaches_the_output_once() -> TestResult {
    scenario(|| {
        let presentation = presentation::encode_presentation_snapshot();
        let cooldowns = presentation::encode_actor_cooldowns(&ActorCooldowns {
            server_now_ms: 1,
            rtt_ms: None,
            entries: Vec::new(),
        })
        .map_err(|error| format!("{error:?}"))?;
        let domains = [
            (presentation::STATE_DOMAIN_WORLD_PRESENTATION, &presentation),
            (presentation::STATE_DOMAIN_ACTOR_COOLDOWNS, &cooldowns),
        ]
        .map(|(domain_id, payload)| DomainSnapshot {
            domain_id,
            revision: 1,
            snapshot_type: 1,
            payload,
        });
        let (mut play, mut server) =
            Server::admit(&[6, presentation::CAPABILITY_PRESENTATION_V1], &domains)?;
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut player = Player::default();
        for _ in 0..10 {
            frame(&mut play, &mut player, &events)?;
        }
        assert!(played(&events).is_empty());

        let mut expected = Vec::new();
        for (base, (cue_id, source, secondary_cue_id)) in (1_u64..).zip([
            (201, PresentationSource::Own, 0),
            (202, PresentationSource::Creatures, 203),
            // The same sound again is another sound.
            (201, PresentationSource::Own, 0),
        ]) {
            let batch = presentation::encode_presentation_batch(&[PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: 1,
                kind: PresentationEventKind::Sound {
                    position: POSITION,
                    cue_id,
                    source,
                    secondary_cue_id,
                },
            }])
            .map_err(|error| format!("{error:?}"))?;
            server.push(
                presentation::STATE_DOMAIN_WORLD_PRESENTATION,
                base,
                presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
                &batch,
            )?;
            expected.push((cue_id, source));
            if secondary_cue_id != 0 {
                expected.push((secondary_cue_id, source));
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while played(&events).len() < expected.len() {
                assert!(Instant::now() < deadline, "sound {cue_id} is not played");
                frame(&mut play, &mut player, &events)?;
                std::thread::yield_now();
            }
            // Later frames do not start it again.
            for _ in 0..100 {
                frame(&mut play, &mut player, &events)?;
            }
            assert_eq!(played(&events), expected);
        }
        let opened = events
            .borrow()
            .iter()
            .filter(|event| matches!(event, Event::Open(_) | Event::Stop))
            .count();
        assert_eq!(opened, 1, "the output is opened once and not stopped");
        Ok(())
    })
}
