//! The window keeps its content while the server is asked.
use super::*;

/// Every text of the window, and how many of its buttons wait.
fn shown(app: &mut App) -> (Vec<String>, usize) {
    let world = app.world_mut();
    let mut texts: Vec<_> = (world.query::<&Text>().iter(world))
        .map(|text| text.0.clone())
        .collect();
    texts.sort();
    let waiting = (world.query_filtered::<&Action, With<InteractionDisabled>>())
        .iter(world)
        .filter(|action| action.kind == Kind::Reroll(1) || action.kind == Kind::Refresh)
        .count();
    (texts, waiting)
}

#[test]
fn prey_slots_stay_while_the_server_is_asked() -> TestResult {
    use oteryn_client_ui::prey::{CommandStatus, PreyResponse, prey};
    let (mut app, mut commands) = fixture()?;
    let (before, waiting) = shown(&mut app);
    assert!(before.iter().any(|text| text == "Slot 1 · Active"));
    assert_eq!(waiting, 0);
    click(&mut app, Kind::Refresh)?;
    assert!(commands.try_recv().is_ok());
    app.update();
    // The same rows, but no second question until the answer.
    assert_eq!(shown(&mut app), (before.clone(), 2));
    let payload = prey::encode_reply(&prey_reply(5, 0)).map_err(|error| format!("{error:?}"))?;
    app.world()
        .non_send::<crate::play::Outbox>()
        .bevy_prey_result(&PreyResponse {
            request: prey::Request::Query,
            status: CommandStatus::Accepted,
            payload,
            current: None,
        });
    app.update();
    assert_eq!(shown(&mut app), (before, 0));
    Ok(())
}

#[test]
fn an_answer_keeps_the_prey_window_and_an_equal_one_its_buttons() -> TestResult {
    use oteryn_client_ui::prey::{CommandStatus, PreyResponse, prey};
    fn refresh(app: &mut App) -> Result<Entity, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| (action.kind == Kind::Refresh).then_some(entity))
            .ok_or_else(|| "refresh".into())
    }
    let answer = |app: &mut App, balance: u8| -> TestResult {
        let payload =
            prey::encode_reply(&prey_reply(balance, 0)).map_err(|error| format!("{error:?}"))?;
        app.world()
            .non_send::<crate::play::Outbox>()
            .bevy_prey_result(&PreyResponse {
                request: prey::Request::Query,
                status: CommandStatus::Accepted,
                payload,
                current: None,
            });
        app.update();
        Ok(())
    };
    let (mut app, mut commands) = fixture()?;
    let overlay = named(&mut app, "prey.overlay")?;
    let frame = named(&mut app, "prey.frame")?;
    let button = refresh(&mut app)?;
    click(&mut app, Kind::Refresh)?;
    assert!(commands.try_recv().is_ok());
    app.update();
    assert_eq!(refresh(&mut app)?, button);
    answer(&mut app, 5)?;
    assert_eq!(refresh(&mut app)?, button);

    // The kept button still asks, and new content is shown in the same window.
    click(&mut app, Kind::Refresh)?;
    assert!(commands.try_recv().is_ok());
    answer(&mut app, 4)?;
    assert!(shown(&mut app).0.iter().any(|text| text.contains("4 / 52")));
    assert_ne!(refresh(&mut app)?, button);
    assert_eq!(named(&mut app, "prey.overlay")?, overlay);
    assert_eq!(named(&mut app, "prey.frame")?, frame);
    Ok(())
}
