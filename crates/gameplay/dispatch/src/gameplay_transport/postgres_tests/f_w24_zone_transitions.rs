use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::presentation::{PresentationEvent, PresentationEventKind};

#[test]
fn f_w24_city_loops_follow_sunrise_sunset_and_exit_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| city_transitions().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "W24 city transitions panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED f_w24_city_loops_follow_sunrise_sunset_and_exit_once");
    Ok(())
}

fn city_transitions() -> TestResult {
    run(async |admin| {
        reset();
        let harness =
            Harness::create_with_admission_seed(admin, "f_w24_cities", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.initialize(&owner).await;
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let (mut cursor, events) = owner
            .observe_sounds(actor, session, u64::MAX)
            .await
            .ok_or("missing ambient cursor")?;
        assert!(events.is_empty());

        // Crystal 201189f8, data-global/scripts/custom/ambient_sounds.lua:1-50,66-107
        // and src/creatures/creatures_definitions.hpp:862-901.
        for (zone, day, night) in [
            ("venore-city", 23, 28),
            ("thais-city", 25, 28),
            ("carlin-city", 25, 28),
            ("edron-city", 3, 36),
            ("kazordoon-city", 15, 41),
            ("port-hope-city", 11, 8),
        ] {
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                for (minute, cue_id) in [(359, night), (360, day), (1049, day), (1050, night)] {
                    states
                        .sounds
                        .ambient(&runtime, actor, session, Some(zone), minute);
                    let (next, events) = states
                        .sounds
                        .observe(&runtime, actor, session, cursor, true)
                        .ok_or("missing city observation")?;
                    if minute == 1049 {
                        assert_eq!(next, cursor, "{zone} before sunset");
                        assert!(events.is_empty(), "{zone} repeated daytime observation");
                    } else {
                        assert_eq!(next, cursor + 1, "{zone} at minute {minute}");
                        assert_cue(&events, cue_id);
                        cursor = next;
                    }
                }
            }
            // The composed owner has no native map facts at this position.
            let (next, events) = owner
                .observe_sounds(actor, session, cursor)
                .await
                .ok_or("missing exit observation")?;
            assert_eq!(next, cursor + 1);
            assert_cue(&events, 0);
            cursor = next;
            assert_eq!(
                owner.observe_sounds(actor, session, cursor).await,
                Some((cursor, Vec::new()))
            );
        }
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .sounds
            .ambient(&runtime, actor, session, Some("unknown-city"), 360);
        assert_eq!(
            states
                .sounds
                .observe(&runtime, actor, session, cursor, true),
            Some((cursor, Vec::new())),
            "an unsupported zone after silence must not publish or advance the cursor"
        );
        Ok(())
    })
}

fn assert_cue(events: &[PresentationEvent], cue_id: u32) {
    assert_eq!(
        events,
        &[PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::AmbientSound { cue_id },
        }]
    );
}
