//! The names and the health bars of others, each turned off alone in the Options window.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors};

const NAMES: [&str; 2] = ["hud.creature_names", "hud.player_names"];
const BARS: &str = "hud.other_health";

/// The names and the health bars that are drawn; a bar has a frame and a gauge.
fn drawn(app: &App) -> Option<(usize, usize)> {
    let play = app.world().non_send::<HostOwner>().play.as_ref()?;
    let strips = &app.world().resource::<Batch>().drawn;
    let bars = strips.iter().filter(|strip| !strip.mana).count() / 2;
    Some((play.view.scene().name_count(), bars))
}

/// Clicks the options on the page behind these controls and closes the window with OK.
fn turn(client: &mut Client, path: &[&str], names: &[&str]) -> TestResult {
    client.open_options(path)?;
    for name in names {
        client.option_click(name)?;
    }
    client.close_options()
}

fn waits_for(client: &mut Client, wanted: (usize, usize)) -> TestResult {
    client
        .wait("the names and the bars", |app| drawn(app) == Some(wanted))
        .map_err(|error| format!("{error}: {:?}, not {wanted:?}", drawn(&client.app)).into())
}

#[test]
fn names_and_health_bars_of_others_are_turned_off_one_without_the_other() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| {
                let reference = |id| EntityRef {
                    identity: [id; 16],
                    generation: 1,
                };
                let actors = vec![
                    actor(EntityKind::Creature, reference(1), "Rat", [101, 100]),
                    actor(EntityKind::Player, reference(2), "Ada", [99, 100]),
                ];
                show_actors(owner, actors.clone())?;
                let looks = actors
                    .into_iter()
                    .map(|entity| oteryn_session::VisibleAppearance {
                        entity,
                        look: None,
                        light: None,
                        forge_stacks: None,
                    })
                    .collect();
                let play = owner.play.as_mut().ok_or("play")?;
                play.view.set_presentations(looks)?;
                Ok(())
            })?;
            waits_for(&mut client, (2, 2))?;
            let path = [
                "options.advanced",
                "options.page.Interface",
                "options.page.Hud",
            ];
            turn(&mut client, &path, &NAMES[..1])?;
            waits_for(&mut client, (1, 2))?;
            // The window opens again on the page it was closed on.
            turn(&mut client, &[], &NAMES[1..])?;
            waits_for(&mut client, (0, 2))?;
            turn(&mut client, &[], &[NAMES[0], NAMES[1], BARS])?;
            waits_for(&mut client, (2, 0))?;
        }
        Ok(())
    })
}
