use super::{TestResult, fixture::debug};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::spell_presentation_publisher::SoundPublisher;
use crate::gameplay_transport::spell_presentations::{
    SpellPresentationOwner,
    tests::{commit_sound_fixture, runtime},
};
use oteryn_protocol_oteryn::presentation::{PresentationEventKind, PresentationSource};

#[test]
fn committed_cast_sound_stops_at_the_observers_interest_boundary() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| observe_cast_at_two_distances().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "cast interest test thread panicked")?
        .map_err(Into::into)
}

fn observe_cast_at_two_distances() -> TestResult {
    let (mut runtime, caster, observer, session) = runtime();
    let observer_session = runtime
        .positioned_actor_census()
        .map_err(debug)?
        .into_iter()
        .find_map(|(actor, _, session)| (actor == observer).then_some(session).flatten())
        .ok_or("observer session")?;
    let mut outbox = SpellPresentationOwner::new(&runtime);
    commit_sound_fixture(&mut outbox, &mut runtime, caster, session);
    let mut publisher = SoundPublisher::default();
    publisher.capture(&mut outbox, &runtime).map_err(debug)?;

    let (revision, nearby) = publisher
        .observe(&runtime, observer, observer_session, 0, true)
        .ok_or("nearby observer")?;
    assert_eq!(nearby.len(), 1);
    assert!(matches!(
        nearby[0].kind,
        PresentationEventKind::Sound {
            cue_id: 1080,
            source: PresentationSource::Others,
            ..
        }
    ));

    let mut position = runtime.read_actor_position(observer).map_err(debug)?;
    let mut movement = runtime.borrow_movement_position();
    // The fixture's caster stays on the original tile; 24 cardinal steps put
    // the observer beyond both reference viewport widths on the same floor.
    for _ in 0..24 {
        let previous = position.position();
        position = movement
            .commit_cardinal(
                position,
                MovementLocalPosition {
                    x: previous.x - 1,
                    ..previous
                },
            )
            .map_err(debug)?;
    }
    assert_eq!(
        publisher.observe(&runtime, observer, observer_session, 0, true),
        Some((revision, Vec::new())),
        "the same retained cast cue must be filtered against the observer's current position"
    );
    Ok(())
}
