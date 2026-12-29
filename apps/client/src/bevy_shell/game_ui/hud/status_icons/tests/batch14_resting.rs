//! The resting area icon over an admitted session. It is the one zone the server tells us
//! about; the wire has no protection or no-logout zone state.
use super::*;
use crate::play::feature_0276_condition_status::protocol::test_support::{
    Error, StatusWindowTest, scenario,
};
use bevy::time::TimeUpdateStrategy;
use oteryn_session::{CommandStatus, rest_status::COMMAND_TYPE_REST_STATUS_QUERY};
use std::time::Duration;

/// Waits for the row's own poll, then answers whether the player stands in a resting area.
fn answer(fixture: &mut StatusWindowTest, sequence: u64, inside: bool) -> Result<(), Error> {
    fixture.wait_for(|app| {
        StatusWindowTest::link(app).is_some_and(|link| link.rest_status_panel().pending)
    })?;
    let payload = RestStatus {
        inside_resting_area: inside,
        streak: 0,
        food_remaining_ms: 60_000,
        health_multiplier: 0,
        mana_multiplier: 0,
        stamina: false,
        soul: false,
    }
    .encode()
    .ok_or("rest payload")?;
    fixture.reply(
        COMMAND_TYPE_REST_STATUS_QUERY,
        sequence,
        CommandStatus::Accepted,
        &payload,
    )?;
    // The answer is in once the request is over.
    fixture.wait_for(|app| {
        StatusWindowTest::link(app).is_some_and(|link| {
            link.rest_status_panel()
                .snapshot
                .is_some_and(|status| status.inside_resting_area == inside)
        })
    })
}

fn shown(fixture: &mut StatusWindowTest) -> Result<Vec<String>, Error> {
    // One more frame draws the answer.
    fixture.app.update();
    Ok(keys(&mut fixture.app).map_err(|error| error.to_string())?)
}

#[test]
fn the_resting_area_icon_comes_and_goes_with_the_zone() -> Result<(), Error> {
    scenario(|| {
        let mut fixture = StatusWindowTest::new(277, false)?;
        let (mut hud, _commands, _outbox) =
            super::super::super::tests::app().map_err(|error| error.to_string())?;
        // The HUD plays the admitted session, on a clock that moves only with its updates.
        let play = fixture
            .app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .take();
        hud.world_mut().non_send_mut::<HostOwner>().play = play;
        hud.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            250,
        )));
        fixture.app = hud;

        answer(&mut fixture, 1, false)?;
        assert_eq!(shown(&mut fixture)?, Vec::<String>::new());
        answer(&mut fixture, 2, true)?;
        assert_eq!(shown(&mut fixture)?, ["Resting Area"]);
        answer(&mut fixture, 3, false)?;
        assert_eq!(shown(&mut fixture)?, Vec::<String>::new());
        Ok(())
    })
}
