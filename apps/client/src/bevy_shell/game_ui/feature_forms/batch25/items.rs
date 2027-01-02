//! The windows that work on one item offer lists and fit their buttons.
use super::{field, fits, reads};
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::PlayLink,
};

#[test]
fn the_item_windows_show_lists_instead_of_item_numbers() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_feature_form_capabilities();
                outbox.bevy_training_selected();
                Ok(())
            })?;
            let windows = [
                (
                    PlayLink::mail_open as fn(&PlayLink),
                    520.,
                    "Selected mailbox (for posting)",
                ),
                (PlayLink::training_open, 540., "Exercise dummy nearby"),
                (PlayLink::timed_item_open, 400., "Carried items"),
            ];
            for (open, width, text) in windows {
                open(client.link()?);
                reads(&mut client, text)?;
                fits(&mut client, width)?;
                // Only the letter is typed.
                assert!(field(&mut client.app, 0).is_none(), "{text}");
                assert!(field(&mut client.app, 1).is_none(), "{text}");
            }
        }
        Ok(())
    })
}
