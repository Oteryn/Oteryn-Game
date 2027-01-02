//! The whole client with the fake server: each key of the survey finds its effect there.
use super::{Probes, Shortcuts};
use crate::{
    automation::survey::{Finding, Verdict},
    bevy_shell::{
        automation::Controls,
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::hud_panes::{SidebarWidgets, Widget},
        owner::HostOwner,
    },
    play::{FeatureForm, feature_0007_chat::protocol::bevy_chat_fixture},
};
use bevy::prelude::*;
use oteryn_client_ui::chat::ComposerMode;
use std::time::{Duration, Instant};

/// The clock of the survey runs ahead, so the test does not wait for the real time.
const FRAME: Duration = Duration::from_millis(100);

struct Driven {
    shortcuts: Shortcuts,
    probes: Probes,
    now: Instant,
    over: bool,
}

fn drive(
    mut driven: NonSendMut<Driven>,
    mut owner: NonSendMut<HostOwner>,
    mut controls: Controls,
    mut commands: Commands,
) {
    let driven = &mut *driven;
    driven.now += FRAME;
    if !driven.over {
        driven.over = driven.shortcuts.advance(
            driven.now,
            &mut owner,
            &mut controls,
            &mut commands,
            &driven.probes,
        );
    }
}

/// Presses the keys of these actions and gives the findings.
fn pressed(keys: &[(&str, &str)]) -> TestResult<Vec<Finding>> {
    pressed_in(Client::new(SIZES[1], |_, _| Ok(()))?, keys)
}

/// The same in a client that the test prepared.
fn pressed_in(mut client: Client, keys: &[(&str, &str)]) -> TestResult<Vec<Finding>> {
    let shortcuts = Shortcuts {
        planned: true,
        left: keys
            .iter()
            .map(|(id, chord)| ((*id).to_owned(), (*chord).to_owned()))
            .collect(),
        ..Shortcuts::default()
    };
    // The windows of the start get their places first.
    for _ in 0..8 {
        client.app.update();
    }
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

/// The key of the skills only opens them, like the keys of its neighbours.
#[test]
fn a_panel_that_a_key_only_opens_is_closed_with_its_own_button() -> TestResult {
    const KEY: [(&str, &str); 1] = [("0279-skill-progress-open", "CTRL+ALT+SHIFT+K")];
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
        let world = client.app.world_mut();
        world
            .resource_mut::<SidebarWidgets>()
            .set_open(Widget::Skills, false);
        client.app.update();
        client.app.update();
        let found = pressed_in(client, &KEY)?;
        let row = found.first().ok_or("a finding")?;
        assert_eq!(row.result, Verdict::Works, "{row:?}");
        assert!(row.detail.contains("module.skills"), "{row:?}");
        assert!(row.detail.contains("its close button"), "{row:?}");

        let found = pressed(&KEY)?;
        let row = found.first().ok_or("a finding")?;
        assert_eq!(row.result, Verdict::NotTested, "{row:?}");
        assert!(row.detail.contains("the skills are open"), "{row:?}");
        Ok(())
    })
}

/// The potions are open behind another form, so their key would show nothing new.
#[test]
fn a_form_that_is_open_already_closes_before_the_next_key() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
        let link = client.link()?;
        for button in ["potions", "conditions"] {
            link.bevy_feature_form_open(FeatureForm::of_button(button).ok_or("form")?);
        }
        for _ in 0..4 {
            client.app.update();
        }
        let found = pressed_in(
            client,
            &[("0381-potion-durations-open", "CTRL+ALT+SHIFT+T")],
        )?;
        let row = found.first().ok_or("a finding")?;
        assert_eq!(row.result, Verdict::Works, "{row:?}");
        assert!(row.detail.contains("feature_form"), "{row:?}");
        Ok(())
    })
}

#[test]
fn a_letter_that_turns_the_character_is_no_dead_key() -> TestResult {
    scenario(|| {
        let client = Client::new(SIZES[1], |_, outbox| {
            bevy_chat_fixture(outbox, Default::default(), Vec::new());
            Ok(())
        })?;
        client.link()?.chat_set_mode(ComposerMode::Off);
        let keys = [
            ("0062-stash-open", "CTRL+S"),
            ("0182-daily-reward-open", "CTRL+D"),
        ];
        let found = pressed_in(client, &keys)?;
        assert_eq!(found.len(), 2, "{found:?}");
        for row in &found {
            assert_eq!(row.result, Verdict::NotTested, "{row:?}");
            assert!(row.detail.contains("turns the character"), "{row:?}");
        }
        // With the chat on the same key opens its window.
        let client = Client::new(SIZES[1], |_, outbox| {
            bevy_chat_fixture(outbox, Default::default(), Vec::new());
            Ok(())
        })?;
        let found = pressed_in(client, &keys[..1])?;
        assert_eq!(
            found.first().ok_or("a finding")?.result,
            Verdict::Works,
            "{found:?}"
        );
        Ok(())
    })
}

#[test]
fn an_open_vip_list_gives_the_reason_of_its_silent_key() {
    let mut shown = super::Shown::default();
    let why = |shown: &super::Shown| super::open_already("0258-vip-presence-open", shown);
    assert_eq!(why(&shown), None);
    shown.windows.push(Widget::Vip.window_id());
    assert!(why(&shown).is_some());
    assert_eq!(super::open_already("0062-stash-open", &shown), None);
}

/// Neither mode is a setting: the client keeps them for the session only.
#[test]
fn the_modes_of_the_session_count_and_are_put_back() -> TestResult {
    scenario(|| {
        let client = Client::new(SIZES[1], |_, outbox| {
            crate::play::PlayLink::bevy_manual_sort_fixture(outbox, true);
            Ok(())
        })?;
        let link = client.link()?;
        let modes = || {
            let messages = link.chat_panel().console.show_server_messages;
            [messages, link.container_manual_sort_active()]
        };
        let before = modes();
        let snapshot = |modes| super::Before {
            evidence: Default::default(),
            shown: Default::default(),
            chat: Default::default(),
            modes,
            preferences: Default::default(),
            playing: Default::default(),
        };
        let at =
            |messages, sort| super::change(&snapshot(before), &snapshot([messages, sort]), &[]);
        assert_eq!(at(before[0], before[1]), None);
        assert!(at(!before[0], before[1]).is_some_and(|said| said.contains("server messages")));
        assert!(at(before[0], !before[1]).is_some_and(|said| said.contains("manual order")));

        let keys = [
            ("utility-toggle-server-messages", "CTRL+M"),
            ("utility-toggle-manual-sort-mode", "SHIFT+S"),
        ];
        let found = pressed_in(client, &keys)?;
        for row in &found {
            assert_eq!(row.result, Verdict::Works, "{row:?}");
        }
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
            modes: Default::default(),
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
            modes: Default::default(),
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
            modes: Default::default(),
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
