//! The whole client on a session whose server answers: what the survey says of a window's buttons.
use super::Contents;
use crate::{
    automation::survey::Verdict,
    bevy_shell::{
        automation::Controls,
        click_harness::{SIZES, TestResult, scenario},
        game_ui::live_client_tests::{
            Live,
            batch17_script::{Answer, Played},
        },
        owner::HostOwner,
    },
};
use bevy::prelude::*;
use oteryn_protocol_oteryn::animus_mastery::{COMMAND_TYPE_ANIMUS_MASTERY_QUERY, encode_page};
use std::time::{Duration, Instant};

struct Driven {
    contents: Contents,
    over: bool,
}

/// The server answers in real time, so the survey keeps its own pace here.
fn drive(
    mut driven: NonSendMut<Driven>,
    mut owner: NonSendMut<HostOwner>,
    mut controls: Controls,
    mut commands: Commands,
) {
    let driven = &mut *driven;
    if !driven.over {
        driven.over =
            driven
                .contents
                .advance(Instant::now(), &mut owner, &mut controls, &mut commands);
    }
}

/// The server sends the same page again, so the window shows nothing new.
#[test]
fn a_refresh_with_the_same_answer_is_no_dead_button() -> TestResult {
    scenario(|| {
        let kind = COMMAND_TYPE_ANIMUS_MASTERY_QUERY;
        let mut played = Played::new(SIZES[1], &[168], &[], move |asked, _| {
            if asked != kind {
                return Ok(Answer::reject(Vec::new()));
            }
            encode_page(1, &["oteryn:creature.dragon".to_owned()])
                .map(Answer::accept)
                .ok_or_else(|| "no page".into())
        })?;
        played.wait("the Animus Mastery session", |app| {
            Live::play(app).is_some_and(|play| play.link.animus_panel().selected)
        })?;
        played.client.app.insert_non_send(Driven {
            contents: Contents::new(&["animus"]),
            over: false,
        });
        played.client.app.add_systems(Last, drive);
        let end = Instant::now() + Duration::from_secs(60);
        while !played.client.app.world().non_send::<Driven>().over {
            assert!(Instant::now() < end, "the survey does not end");
            played.client.app.update();
            std::thread::yield_now();
        }
        let driven = played
            .client
            .app
            .world_mut()
            .remove_non_send::<Driven>()
            .ok_or("the survey is gone")?;
        let found = driven.contents.finish();
        assert!(
            found.iter().all(|row| row.result == Verdict::Works),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|row| row.detail.starts_with("1 buttons answered")),
            "{found:?}"
        );
        // The window asked once as it opened, and its button once.
        assert_eq!(played.unread(kind).len(), 2, "{found:?}");
        Ok(())
    })
}
