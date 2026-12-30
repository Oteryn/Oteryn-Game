//! The icon row over an admitted session: the server's answers alone fill and empty it.
use super::*;
use crate::play::feature_0276_condition_status::protocol::test_support::{
    Error, StatusWindowTest, scenario,
};
use bevy::time::TimeUpdateStrategy;
use oteryn_session::CommandStatus;
use std::time::Duration;

/// `COMMAND_TYPE` of the condition status read.
const CONDITION_STATUS: u32 = 492;

/// Waits for the row's own poll, then answers it with `conditions`.
fn answer(
    fixture: &mut StatusWindowTest,
    sequence: u64,
    conditions: Vec<ActiveCondition>,
) -> Result<(), Error> {
    fixture.wait_for(|app| {
        StatusWindowTest::link(app).is_some_and(|link| link.condition_status_panel().pending)
    })?;
    let payload = ConditionStatus { conditions }
        .encode()
        .ok_or("conditions payload")?;
    fixture.reply(
        CONDITION_STATUS,
        sequence,
        CommandStatus::Accepted,
        &payload,
    )
}

fn shown(fixture: &mut StatusWindowTest) -> Result<(Vec<String>, Option<Display>), Error> {
    let keys = keys(&mut fixture.app).map_err(|error| error.to_string())?;
    let row = row(&mut fixture.app).map_err(|error| error.to_string())?;
    let node = fixture.app.world().get::<Node>(row);
    Ok((keys, node.map(|node| node.display)))
}

#[test]
fn a_condition_icon_appears_and_disappears_with_the_servers_answers() -> Result<(), Error> {
    scenario(|| {
        let mut fixture = StatusWindowTest::new(276, false)?;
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
        fixture.app.update();
        assert_eq!(shown(&mut fixture)?, (Vec::new(), Some(Display::None)));

        let poison = ActiveCondition {
            icon: 1,
            sub_id: 0,
            remaining_ms: 5_000,
        };
        answer(&mut fixture, 1, vec![poison])?;
        fixture.wait_for(|app| keys(app).is_ok_and(|keys| !keys.is_empty()))?;
        assert_eq!(
            shown(&mut fixture)?,
            (vec!["Poison".to_owned()], Some(Display::Flex))
        );

        answer(&mut fixture, 2, Vec::new())?;
        fixture.wait_for(|app| keys(app).is_ok_and(|keys| keys.is_empty()))?;
        assert_eq!(shown(&mut fixture)?, (Vec::new(), Some(Display::None)));
        Ok(())
    })
}
