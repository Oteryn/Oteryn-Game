//! The looped sound of an area, from the server's frames to the output that plays it.
use super::*;

/// The area loops the output was told to play, in order; 0 is silence.
fn loops(events: &Rc<RefCell<Vec<Event>>>) -> Vec<u32> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            Event::Render(_, cues, _) => Some(cues),
            _ => None,
        })
        .flatten()
        .filter(|cue| cue.ambient)
        .map(|cue| cue.id)
        .collect()
}

/// One client frame of a window that lost the keyboard.
fn frame_in_background(play: &mut ActivePlay, player: &mut Player<Recording>) -> TestResult {
    play.view
        .tick(&play.link)
        .map_err(|error| format!("{error:?}"))?;
    player.poll(Some((1, &mut play.view)), false, |_| {
        Err("nothing opens in the background".into())
    });
    Ok(())
}

/// The loop of the second area takes the place of the first one, once, and the first one does not
/// come back when the window gets the keyboard again.
#[test]
fn another_area_replaces_the_loop_of_the_first() -> TestResult {
    scenario(|| {
        let (mut play, mut server) = Server::admit(
            &[6, presentation::CAPABILITY_AMBIENT_SOUND_V1],
            &[DomainSnapshot {
                domain_id: presentation::STATE_DOMAIN_AMBIENT_SOUND,
                revision: 0,
                snapshot_type: 1,
                payload: &[],
            }],
        )?;
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut player = Player::default();
        for _ in 0..10 {
            frame(&mut play, &mut player, &events)?;
        }
        assert!(loops(&events).is_empty());

        let mut expected = Vec::new();
        for (base, cue_id) in (0_u64..).zip([25, 26, 0]) {
            let batch = presentation::encode_presentation_batch(&[PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: 1,
                kind: PresentationEventKind::AmbientSound { cue_id },
            }])
            .map_err(|error| format!("{error:?}"))?;
            server.push(presentation::STATE_DOMAIN_AMBIENT_SOUND, base, 1, &batch)?;
            expected.push(cue_id);
            let deadline = Instant::now() + Duration::from_secs(30);
            while loops(&events).len() < expected.len() {
                assert!(
                    Instant::now() < deadline,
                    "area loop {cue_id} is not played, only {:?}",
                    loops(&events)
                );
                frame(&mut play, &mut player, &events)?;
                std::thread::yield_now();
            }
            // Later frames do not start it again.
            for _ in 0..100 {
                frame(&mut play, &mut player, &events)?;
            }
            assert_eq!(loops(&events), expected);

            // The output stops in the background and goes on with the area of now.
            for _ in 0..10 {
                frame_in_background(&mut play, &mut player)?;
            }
            assert_eq!(loops(&events), expected);
            assert_eq!(events.borrow().last(), Some(&Event::Stop));
            for _ in 0..10 {
                frame(&mut play, &mut player, &events)?;
            }
            if cue_id != 0 {
                expected.push(cue_id);
            }
            assert_eq!(loops(&events), expected);
        }
        Ok(())
    })
}
