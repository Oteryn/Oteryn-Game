//! The whole client with the fake server: each key of the survey finds its effect there.
use super::{Probes, Shortcuts};
use crate::{
    automation::survey::{Finding, Verdict},
    bevy_shell::{
        automation::Controls,
        click_harness::{Client, SIZES, TestResult, scenario},
        owner::HostOwner,
    },
};
use bevy::prelude::*;
use std::time::{Duration, Instant};

/// The clock of the survey runs ahead, so the test does not wait for the real time.
const FRAME: Duration = Duration::from_millis(100);

struct Driven {
    shortcuts: Shortcuts,
    probes: Probes,
    now: Instant,
    over: bool,
}

fn drive(mut driven: NonSendMut<Driven>, mut owner: NonSendMut<HostOwner>, mut controls: Controls) {
    let driven = &mut *driven;
    driven.now += FRAME;
    if !driven.over {
        driven.over =
            driven
                .shortcuts
                .advance(driven.now, &mut owner, &mut controls, &driven.probes);
    }
}

/// Presses the keys of these actions and gives the findings.
fn pressed(keys: &[(&str, &str)]) -> TestResult<Vec<Finding>> {
    let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
    let shortcuts = Shortcuts {
        planned: true,
        left: keys
            .iter()
            .map(|(id, chord)| ((*id).to_owned(), (*chord).to_owned()))
            .collect(),
        ..Shortcuts::default()
    };
    client.app.insert_non_send(Driven {
        shortcuts,
        probes: Probes::default(),
        now: Instant::now(),
        over: false,
    });
    client.app.add_systems(Update, drive);
    for _ in 0..400 * keys.len() {
        client.app.update();
        if client.app.world().non_send::<Driven>().over {
            break;
        }
    }
    let driven = client
        .app
        .world_mut()
        .remove_non_send::<Driven>()
        .ok_or("the survey is gone")?;
    Ok(driven.shortcuts.finish())
}

#[test]
fn a_key_that_opens_a_window_works_and_a_dead_one_is_broken() -> TestResult {
    scenario(|| {
        let found = pressed(&[
            ("0279-skill-progress-open", "ALT+S"),
            ("utility-toggle-sound", "CTRL+SHIFT+F12"),
            ("0021-logout-logout-q", "CTRL+Q"),
        ])?;
        let results: Vec<_> = found.iter().map(|row| row.result).collect();
        assert_eq!(
            results,
            [Verdict::Works, Verdict::Broken, Verdict::NotTested],
            "{found:?}"
        );
        Ok(())
    })
}

#[test]
fn a_changed_setting_counts_and_is_put_back() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
        let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
        let keys = super::keys(&owner.settings.preferences);
        assert!(keys.len() > 60, "only {} keys", keys.len());
        let mut two = owner.settings.preferences.clone();
        let (id, _) = keys.front().ok_or("a key")?;
        two.rebind_secondary(id, "CTRL+SHIFT+F12")
            .map_err(|error| format!("{error:?}"))?;
        let second = (id.clone(), "CTRL+SHIFT+F12".to_owned());
        assert!(super::keys(&two).contains(&second));
        let before = super::Before {
            evidence: Default::default(),
            shown: Default::default(),
            chat: Default::default(),
            preferences: owner.settings.preferences.clone(),
            playing: owner.settings.preferences.clone(),
        };
        let mut other = before.preferences.clone();
        other.audio.muted = !other.audio.muted;
        owner.settings.apply(other.clone());
        let after = super::Before {
            evidence: Default::default(),
            shown: Default::default(),
            chat: Default::default(),
            preferences: other,
            playing: before.playing.clone(),
        };
        assert_eq!(
            super::change(&before, &after, &[]).as_deref(),
            Some("a setting changed")
        );
        // An unseen message is no effect of the key, and neither is an older line beside it.
        let mut unseen = super::Before {
            preferences: before.preferences.clone(),
            ..after
        };
        unseen.evidence.heard[0] += 1;
        unseen.evidence.said = vec!["Older".into()];
        let mut older = super::Before {
            evidence: unseen.evidence.clone(),
            shown: Default::default(),
            chat: Default::default(),
            preferences: before.preferences.clone(),
            playing: before.playing.clone(),
        };
        older.evidence.heard[0] = 0;
        assert_eq!(super::change(&older, &unseen, &["Newer".into()]), None);
        assert!(super::change(&older, &unseen, &["Older".into()]).is_some());
        super::restore(&before, &mut owner);
        assert!(owner.settings.preferences == before.preferences);
        Ok(())
    })
}
