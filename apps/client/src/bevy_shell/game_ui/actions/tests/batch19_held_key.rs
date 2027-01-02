//! A slot key held down with a delay from the options, over the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::{CombatCommand, PlayCommand},
};
use oteryn_input_actions::ButtonState;
use std::time::{Duration, Instant};

const KEY: &str = "F5";
const SPELL: u32 = 71;

/// The spells that the client asked for since the last call.
fn casts(client: &mut Client) -> usize {
    let mut count = 0;
    while let Ok(command) = client.commands.try_recv() {
        if matches!(command, PlayCommand::Combat(CombatCommand::Cast(id)) if id.get() == SPELL) {
            count += 1;
        }
    }
    count
}

/// OTClient's `hotkeyDelay` option is the shortest time between two uses of a held hotkey.
#[test]
fn a_held_slot_key_casts_again_only_after_the_delay_of_the_options() -> TestResult {
    const REPEATS: u32 = 3;
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, _| {
            let link = &owner.play.as_ref().ok_or("play")?.link;
            assert!(link.spell_bar_bind(&[
                SPELL.to_string(),
                String::new(),
                String::new(),
                String::new(),
            ]));
            assert!(link.bind_action_key(0, KEY));
            Ok(())
        })?;
        client.open_options(&["options.advanced", "options.page.Controls"])?;
        // The slider goes from 0 to 1000 ms and starts at 0.
        client.option_slide("controls.keyboard_delay", -0.8)?;
        client.close_options()?;
        let delay = {
            let owner = client.app.world().non_send::<HostOwner>();
            owner.settings.preferences.controls.keyboard_delay_ms
        };
        assert!((700..=900).contains(&delay), "the slider chose {delay} ms");
        let delay = Duration::from_millis(delay.into());

        client.drain();
        let start = Instant::now();
        client.hold_chord(KEY, ButtonState::Pressed, false)?;
        assert_eq!(casts(&mut client), 1, "the press itself casts at once");
        let mut repeated = 0;
        while repeated < REPEATS {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "only {repeated} repeats while the key was held"
            );
            client.hold_chord(KEY, ButtonState::Pressed, true)?;
            let now = casts(&mut client);
            assert!(now <= 1, "one event cast {now} times");
            if now == 1 {
                repeated += 1;
                assert!(
                    start.elapsed() >= delay * repeated,
                    "repeat {repeated} came after {:?}, the delay is {delay:?}",
                    start.elapsed()
                );
            }
        }

        client.hold_chord(KEY, ButtonState::Released, false)?;
        for _ in 0..3 {
            client.app.update();
        }
        assert_eq!(casts(&mut client), 0, "the released key cast");
        Ok(())
    })
}

/// `ActionButtonLogic.lua` of OTClient: the first repeat of a held key comes half a second after
/// the press and the next ones at least 600 ms apart, however fast the keyboard repeats.
#[test]
fn a_held_slot_key_repeats_after_half_a_second_and_then_every_600_ms() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, _| {
            let link = &owner.play.as_ref().ok_or("play")?.link;
            assert!(link.spell_bar_bind(&[
                SPELL.to_string(),
                String::new(),
                String::new(),
                String::new(),
            ]));
            assert!(link.bind_action_key(0, KEY));
            Ok(())
        })?;
        client.drain();
        let start = Instant::now();
        client.hold_chord(KEY, ButtonState::Pressed, false)?;
        assert_eq!(casts(&mut client), 1, "the press itself casts at once");
        for (repeat, due) in [500, 1100, 1700].into_iter().enumerate() {
            loop {
                assert!(
                    start.elapsed() < Duration::from_secs(30),
                    "repeat {repeat} never came"
                );
                client.hold_chord(KEY, ButtonState::Pressed, true)?;
                if casts(&mut client) > 0 {
                    break;
                }
            }
            assert!(
                start.elapsed() >= Duration::from_millis(due),
                "repeat {repeat} came after {:?}",
                start.elapsed()
            );
        }
        client.hold_chord(KEY, ButtonState::Released, false)?;
        client.drain();
        assert_eq!(casts(&mut client), 0, "the released key cast");
        Ok(())
    })
}
