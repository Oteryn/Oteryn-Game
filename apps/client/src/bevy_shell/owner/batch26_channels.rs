//! The Change Channel window with the player's mouse over the whole client, on the local
//! Platform, Gateway and TLS game server with two Channels.
use super::HostOwner;
use crate::{
    account_services::test_server::test_thread,
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, player_keys::button_captioned},
        game_ui::live_client_tests::batch23_answers::toolbar,
        owner::Phase,
    },
    native_entry::test_support::{
        Stack,
        channel_node::{self, CHANNEL_B, OTHERS},
    },
    reentry::Reentry,
};
use bevy::prelude::*;
use oteryn_client_ui::channel_switch::ChannelSwitchPanel;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

const BUTTON: &str = "shell.change_channel";
/// An admission builds a whole session, so it may take longer than a click.
const ENTRY: Duration = Duration::from_secs(60);

fn panel(app: &App) -> Option<ChannelSwitchPanel> {
    let owner = app.world().non_send::<HostOwner>();
    Some(owner.play.as_ref()?.link.channel_switch_panel())
}

/// Runs frames until the client plays on the Channel, then shows the window's button.
fn enter(client: &mut Client, stack: &Stack, admissions: usize) -> TestResult {
    let end = Instant::now() + ENTRY;
    loop {
        client.app.update();
        let owner = client.app.world().non_send::<HostOwner>();
        if owner.phase == Phase::Playing
            && stack.admissions.load(Ordering::SeqCst) == admissions
            && panel(&client.app).is_some_and(|panel| panel.selected)
        {
            break;
        }
        if Instant::now() >= end {
            return Err(format!("admission {admissions}: {}", owner.status).into());
        }
        std::thread::yield_now();
    }
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    owner.settings.preferences.toolbar_order = Some(vec![BUTTON.into()]);
    Ok(())
}

/// Clicks the toolbar button and waits for the table with the server's numbers.
fn open(client: &mut Client) -> TestResult {
    client.click(BUTTON, |app| toolbar(app, BUTTON))?;
    client.wait("the channel table", |app| {
        panel(app).is_some_and(|panel| {
            panel.open
                && !panel.pending
                && panel.status.is_some()
                && panel.rows.len() == 2
                && panel.rows.iter().all(|row| row.online.is_some())
        })
    })
}

fn press(client: &mut Client, caption: &str) -> TestResult {
    client.click(caption, |app| button_captioned(app, caption))
}

fn reads(client: &mut Client, part: &str) -> TestResult {
    client.wait(part, |app| {
        let world = app.world_mut();
        world
            .query::<(&Text, &ComputedNode, &InheritedVisibility)>()
            .iter(world)
            .any(|(text, node, visibility)| {
                visibility.get() && node.size().cmpgt(Vec2::ZERO).all() && text.0.contains(part)
            })
    })
}

#[test]
fn the_clicked_second_channel_is_entered_and_the_cooldown_refuses_the_way_back() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let first = stack.config().channel_ref;
        let second = channel_node::uuid(CHANNEL_B).ok_or("Channel B")?;
        let switches = || stack.node.switches.load(Ordering::SeqCst);
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            owner.leave("logged out");
            let mut entry = Reentry::new(
                crate::ClientBootstrap::new()?
                    .with_shared_frontend()
                    .with_native_login(stack.config()),
            );
            assert!(entry.request());
            owner.entry = Some(entry);
        }
        enter(&mut client, &stack, 1)?;

        // The table shows the load that the server counted, this character on the first Channel.
        open(&mut client)?;
        reads(&mut client, "First | Optional PvP | ")?;
        reads(&mut client, &format!(" | {} | Current", OTHERS[0] + 1))?;
        reads(&mut client, "Second | Open PvP | ")?;
        reads(&mut client, &format!(" | {} | Available", OTHERS[1]))?;
        press(&mut client, "First")?;
        reads(&mut client, "You are already on this channel.")?;
        press(&mut client, "Ok")?;

        // Cancel of the question changes nothing.
        press(&mut client, "Second")?;
        reads(&mut client, "Do you want to change to channel Second?")?;
        reads(&mut client, "Warning: this is an Open PvP channel.")?;
        press(&mut client, "Cancel")?;
        client.wait("the window closed", |app| {
            panel(app).is_some_and(|panel| !panel.open)
                && !app.world().non_send::<HostOwner>().modal_active()
        })?;
        assert_eq!(switches(), 0);

        open(&mut client)?;
        press(&mut client, "Second")?;
        reads(&mut client, "Do you want to change to channel Second?")?;
        press(&mut client, "Ok")?;
        enter(&mut client, &stack, 2)?;
        assert_eq!(switches(), 1);
        let logins: Vec<_> = stack
            .requests()
            .into_iter()
            .filter(|request| request.starts_with("POST /v1/login"))
            .collect();
        assert!(
            logins.len() == 2 && logins[0].contains(&first) && logins[1].contains(CHANNEL_B),
            "{logins:?}"
        );

        // On the second Channel: a click on the first one shows the cooldown and asks nothing.
        open(&mut client)?;
        assert_eq!(
            panel(&client.app).and_then(|panel| panel.current),
            Some(second)
        );
        reads(&mut client, &format!(" | {} | Wait ", OTHERS[0]))?;
        press(&mut client, "First")?;
        reads(&mut client, "You can change the channel again in ")?;
        assert!(button_captioned(&mut client.app, "First").is_none());
        press(&mut client, "Ok")?;
        client.shown("the table again", |app| button_captioned(app, "First"))?;
        assert_eq!(switches(), 1);
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
