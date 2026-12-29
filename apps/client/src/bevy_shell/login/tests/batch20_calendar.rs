//! The news window's buttons under the mouse on the login screen of the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult as ClientResult, scenario};

const EVENTS: &str = r#"{"news":[{"title":"Server save","body":"Every morning"}],"events":[{"year":2027,"month":1,"day":12,"title":"Winter gathering","body":"Meet at the town square"},{"year":2027,"month":2,"day":3,"title":"Double experience","body":"All day long"}]}"#;

/// Clicks the button and waits until the window's text passes.
fn press(client: &mut Client, action: Action, passes: fn(&str) -> bool) -> ClientResult {
    client.click("the news button", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Action)>()
            .iter(world)
            .find_map(|(entity, found)| (*found == action).then_some(entity))
    })?;
    client.app.update();
    let shown = body(&mut client.app)?;
    if passes(&shown) {
        Ok(())
    } else {
        Err(format!("the window reads {shown:?}").into())
    }
}

#[test]
fn the_calendar_button_and_the_month_buttons_show_the_events_of_each_month() -> ClientResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            {
                let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
                owner.leave("logged out");
                owner.request_login();
                let state = &mut owner.login.bulletin;
                state.receive(EVENTS)?;
                // The calendar opens on the month of the clock; the test stands in January 2027.
                state.browser = Some(crate::bulletin::Browser::new(2027, 1, EVENTS)?);
            }
            press(&mut client, Action::News, |text| {
                text.contains("Server save") && !text.contains("Winter gathering")
            })?;
            let january = |text: &str| {
                text.contains("2027-01")
                    && text.contains("12: Winter gathering — Meet at the town square")
                    && !text.contains("Double experience")
            };
            press(&mut client, Action::Calendar, january)?;
            press(&mut client, Action::Next, |text| {
                text.contains("2027-02")
                    && text.contains("3: Double experience — All day long")
                    && !text.contains("Winter gathering")
            })?;
            press(&mut client, Action::Previous, january)?;
        }
        Ok(())
    })
}
