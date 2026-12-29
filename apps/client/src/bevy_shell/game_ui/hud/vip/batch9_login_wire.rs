//! A VIP logs in and out: the server's frames to the row and the notice the player sees.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{Live, Server},
};
use oteryn_session::test_support::wire::{
    DomainSnapshot, channel_switch, chat, vip,
    vip_presence::{self, PresenceBatch, PresenceEntry, Status},
};
use std::time::{Duration, Instant};

/// OTClient's `setVipState` colours.
const ONLINE: [u8; 3] = [95, 247, 95];
const OFFLINE: [u8; 3] = [247, 95, 95];
const ALICE: u64 = 1;
const LIST: &str = r#"{"consent_revision":0,"consents":[],"entries":[{"confirmed":true,"description":"","entry":1,"groups":[],"icon":0,"name":"Alice","notify":true}],"groups":[],"next_entry":0,"shown":true}"#;

/// The client in the game with the VIP list open and "Alice" on it.
fn vip_list(size: [u32; 2], capabilities: &[u32]) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let (play, server) = Server::admit(
        capabilities,
        &[DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 0,
            snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &rooms,
        }],
    )?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !play.link.vip_panel().selected {
        assert!(Instant::now() < deadline, "the session has no VIP list");
        std::thread::yield_now();
    }
    let client = Client::new(size, |owner, _| {
        let mut preferences = owner.settings.preferences.clone();
        preferences.visible_panels.push("vip".into());
        owner.settings.apply(preferences);
        owner.play = Some(play);
        Ok(())
    })?;
    let mut live = Live { client, server };
    let (kind, query) = vip::encode_request(&vip::Request {
        operation: vip::Operation::Query,
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.command(1, kind, &query)?;
    let answer = vip::encode_result(1, 1, 0, 0, LIST).map_err(|error| format!("{error:?}"))?;
    live.server.accept(1, &answer)?;
    live.client
        .wait("the row of Alice", |app| row(app).is_some())?;
    Ok(live)
}

/// The caption of Alice's row and its colour.
fn row(app: &mut App) -> Option<(String, [u8; 3])> {
    let world = app.world_mut();
    world
        .query::<(&VipNameLabel, &Text, &TextColor)>()
        .iter(world)
        .find(|(label, _, _)| label.entry == ALICE)
        .map(|(_, text, colour)| (text.0.clone(), colour.0.to_srgba().to_u8_array_no_alpha()))
}

/// The server's whole VIP status list, which creates `revision` of the chat domain.
fn publish(live: &mut Live, revision: u64, status: Status, announce: bool) -> TestResult {
    let batch = PresenceBatch {
        entries: vec![PresenceEntry {
            entry: ALICE,
            name: "Alice".into(),
            status,
            announce,
            confirmed_for_ms: if status == Status::Online {
                vip_presence::CONFIRMED_FOR_MS
            } else {
                0
            },
            channel: None,
        }],
    };
    let payload = vip_presence::encode(&batch).map_err(|error| format!("{error:?}"))?;
    live.server.push(
        chat::STATE_DOMAIN_CHAT,
        revision - 1,
        vip_presence::DELTA_TYPE_VIP_PRESENCE_V1,
        &payload,
    )
}

/// Waits for the colour of the row. The style files round the reference's colours by one.
fn row_turns(live: &mut Live, expected: [u8; 3]) -> TestResult {
    live.client
        .wait(&format!("a row of the colour {expected:?}"), |app| {
            row(app).is_some_and(|(text, colour)| {
                text.starts_with("Alice")
                    && colour
                        .iter()
                        .zip(expected)
                        .all(|(shown, wanted)| shown.abs_diff(wanted) <= 1)
            })
        })
}

/// The text nodes with this start.
fn notices(app: &mut App, start: &str) -> Vec<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text)>()
        .iter(world)
        .filter(|(_, text)| text.0.lines().any(|line| line.starts_with(start)))
        .map(|(entity, _)| entity)
        .collect()
}

/// The player sees one notice that starts so.
fn notice(live: &mut Live, start: &str) -> TestResult {
    live.client
        .shown(start, |app| notices(app, start).first().copied())?;
    assert_eq!(notices(&mut live.client.app, start).len(), 1);
    Ok(())
}

const CAPABILITIES: [u32; 4] = [
    6,
    chat::CAPABILITY_CHAT_V1,
    vip::CAPABILITY_VIP_V1,
    vip_presence::CAPABILITY_VIP_PRESENCE_V1,
];

#[test]
fn a_vip_row_turns_green_at_the_login_and_red_at_the_logout() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = vip_list(size, &CAPABILITIES)?;
            publish(&mut live, 1, Status::Offline, false)?;
            row_turns(&mut live, OFFLINE)?;
            publish(&mut live, 2, Status::Online, true)?;
            row_turns(&mut live, ONLINE)?;
            publish(&mut live, 3, Status::Offline, true)?;
            row_turns(&mut live, OFFLINE)?;
        }
        Ok(())
    })
}

/// OTClient's `onVipStateChange`: "Alice has logged in." and "Alice has logged out.". This
/// server also selects the capability that adds the channel behind these words.
#[test]
fn a_vip_login_and_logout_show_one_notice_each() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut capabilities = CAPABILITIES.to_vec();
            capabilities.push(channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1);
            let mut live = vip_list(size, &capabilities)?;
            publish(&mut live, 1, Status::Offline, false)?;
            row_turns(&mut live, OFFLINE)?;
            assert!(notices(&mut live.client.app, "Alice has logged").is_empty());
            publish(&mut live, 2, Status::Online, true)?;
            row_turns(&mut live, ONLINE)?;
            notice(&mut live, "Alice has logged in")?;
            publish(&mut live, 3, Status::Offline, true)?;
            notice(&mut live, "Alice has logged out")?;
        }
        Ok(())
    })
}
