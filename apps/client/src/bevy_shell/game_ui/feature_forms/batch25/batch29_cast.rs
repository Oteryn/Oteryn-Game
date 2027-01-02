//! The caster's two windows: the settings that start and stop the own cast, and its chat with
//! the moderation of one viewer.
use super::{fill, fits, pick, press, press_own, reads, typed, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
        texts,
    },
};
use oteryn_protocol_oteryn::cast::{DELTA_TYPE_CAST_ROSTER, Message};
use oteryn_session::test_support::wire::DomainSnapshot;

const CONTROL: u32 = 502;
const CONSENT: u32 = 503;
const REPLY: u32 = 504;
const MODERATE: u32 = 505;
/// The domain of the caster's own chat.
const CHAT_DOMAIN: u32 = 103;
const FIRST: [u8; 16] = [4; 16];
const SECOND: [u8; 16] = [0xab; 16];

fn state(revision: u64, delay: u16, count: u8) -> Message {
    Message::CasterState {
        cast_id: [1; 16],
        revision,
        epoch: 1,
        delay,
        count,
    }
}

/// `cast.rs` (`dispatch-combat`): an answer, or none for what the server refuses. The account's
/// saved access is at revision 3.
fn control(running: &mut Option<u16>, message: &Message) -> Result<Option<Message>, String> {
    Ok(match *message {
        Message::ControlQuery => Some(running.map_or(Message::End, |delay| state(7, delay, 2))),
        Message::ConsentQuery => Some(Message::ConsentState {
            revision: 5,
            allowed: false,
        }),
        Message::ConsentSet { revision, allowed } => Some(Message::ConsentState {
            revision: revision + 1,
            allowed,
        }),
        Message::Start {
            access_revision: 3,
            delay,
            ..
        } => {
            *running = Some(delay);
            Some(state(7, delay, 0))
        }
        Message::Start { .. } => None,
        Message::Stop { .. } => {
            *running = None;
            Some(Message::End)
        }
        _ => return Err(fault(message)),
    })
}

fn wire(message: Option<Message>) -> Result<Answer, String> {
    match message {
        Some(message) => message.encode().map(Answer::accept).map_err(fault),
        None => Ok(Answer::reject(Vec::new())),
    }
}

fn sent(played: &mut Played, kind: u32) -> TestResult<Message> {
    Ok(Message::decode(&played.sent(kind)?).map_err(fault)?)
}

/// Opens the cast settings with their keys; the window reads the state of the own cast.
fn settings(played: &mut Played) -> TestResult {
    played.client.wait("the cast of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.cast_control_panel().selected)
    })?;
    played.client.press_chord("CTRL+ALT+SHIFT+S")?;
    assert_eq!(sent(played, CONTROL)?, Message::ControlQuery);
    Ok(())
}

#[test]
fn the_cast_starts_with_the_typed_settings_and_ends_with_stop() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut running = None;
            let script = move |_: u32, payload: &[u8]| {
                wire(control(
                    &mut running,
                    &Message::decode(payload).map_err(fault)?,
                )?)
            };
            let mut played = Played::new(size, &[290, 292], &[], script)?;
            settings(&mut played)?;
            reads(&mut played.client, "Casting off")?;
            press(&mut played.client, "Stop")?;
            reads(&mut played.client, "No active cast")?;

            // Being shown in casts is its own consent, set at the revision that was read.
            press(&mut played.client, "Read consent")?;
            assert_eq!(sent(&mut played, CONSENT)?, Message::ConsentQuery);
            reads(&mut played.client, "Allow me to be shown in casts: off")?;
            press(&mut played.client, "Allow shown")?;
            assert_eq!(
                sent(&mut played, CONSENT)?,
                Message::ConsentSet {
                    revision: 5,
                    allowed: true
                }
            );
            reads(&mut played.client, "Allow me to be shown in casts: on")?;

            fits(&mut played.client, 430.)?;
            press_own(&mut played.client, "60 s")?;
            for (number, text) in [(1, "10"), (3, "2")] {
                fill(&mut played.client, number, text)?;
            }
            press_own(
                &mut played.client,
                "Viewers need the password from the account settings",
            )?;
            let start = |access_revision| Message::Start {
                revision: 0,
                access_revision,
                delay: 60,
                cap: 10,
                password: true,
            };
            press(&mut played.client, "Start / apply")?;
            assert_eq!(sent(&mut played, CONTROL)?, start(2));
            reads(&mut played.client, "Cast unavailable")?;
            reads(&mut played.client, "Casting off")?;

            fill(&mut played.client, 3, "3")?;
            press(&mut played.client, "Start / apply")?;
            assert_eq!(sent(&mut played, CONTROL)?, start(3));
            reads(
                &mut played.client,
                "Casting on · 0 viewers · delay 60 s · limit 10",
            )?;
            press(&mut played.client, "Refresh cast")?;
            assert_eq!(sent(&mut played, CONTROL)?, Message::ControlQuery);
            reads(&mut played.client, "Casting on · 2 viewers")?;

            press(&mut played.client, "Stop")?;
            assert_eq!(sent(&mut played, CONTROL)?, Message::Stop { revision: 7 });
            reads(&mut played.client, "Casting off · 0 viewers")?;
            assert!(played.unread(CONTROL).is_empty(), "more than was clicked");
        }
        Ok(())
    })
}

/// Closes the shown form.
fn close(client: &mut Client) -> TestResult {
    press(client, "Close")?;
    client.wait("the form to close", |app| window(app).is_none())
}

/// What `cast_chat_lines` (`dispatch-combat`) sends the caster.
fn push(played: &mut Played, base: u64, kind: u32, message: &Message) -> TestResult {
    let payload = message.encode().map_err(fault)?;
    played.push(CHAT_DOMAIN, base, kind, payload)
}

fn roster(subjects: Vec<[u8; 16]>) -> Message {
    Message::CasterRoster {
        revision: 9,
        subjects,
    }
}

#[test]
fn the_reply_goes_to_the_cast_room_and_ban_names_the_second_viewer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let empty = Message::CasterChatEmpty.encode().map_err(fault)?;
            let chat = DomainSnapshot {
                domain_id: CHAT_DOMAIN,
                snapshot_type: 1,
                revision: 1,
                payload: &empty,
            };
            let mut asked = false;
            let script = move |_: u32, payload: &[u8]| {
                wire(match Message::decode(payload).map_err(fault)? {
                    Message::ControlQuery | Message::Reply(_) => Some(state(9, 30, 2)),
                    // The first ban is refused.
                    Message::Moderate { .. } => {
                        std::mem::replace(&mut asked, true).then(|| state(9, 30, 1))
                    }
                    other => return Err(fault(other)),
                })
            };
            let mut played = Played::new(size, &[290, 291], &[chat], script)?;
            settings(&mut played)?;
            reads(&mut played.client, "Casting on · 2 viewers")?;
            close(&mut played.client)?;

            push(
                &mut played,
                1,
                DELTA_TYPE_CAST_ROSTER,
                &roster(vec![FIRST, SECOND]),
            )?;
            let line = Message::CasterLine {
                handle: SECOND,
                text: "Viewer-2: first".into(),
            };
            push(&mut played, 2, 1, &line)?;
            played.client.press_chord("CTRL+ALT+SHIFT+H")?;
            reads(&mut played.client, "Viewers: 2")?;
            reads(&mut played.client, "Viewer 2: first")?;
            fits(&mut played.client, 520.)?;
            // Nobody has to copy the number of a viewer.
            let hidden = typed(SECOND);
            let root = window(&mut played.client.app).ok_or("no window")?;
            assert!(!texts(played.client.app.world(), root).contains(&hidden));

            fill(&mut played.client, 0, "Hello all")?;
            press(&mut played.client, "Reply")?;
            assert_eq!(
                sent(&mut played, REPLY)?,
                Message::Reply("Hello all".into())
            );
            reads(&mut played.client, "Cast action applied")?;

            press(&mut played.client, "Ban")?;
            reads(&mut played.client, "Select a viewer handle from cast chat")?;
            pick(&mut played.client, "Viewer 2")?;
            for answer in ["Cast action refused", "Cast action applied"] {
                press(&mut played.client, "Ban")?;
                let moderation = sent(&mut played, MODERATE)?;
                let Message::Moderate { key, .. } = moderation else {
                    return Err(format!("no moderation: {moderation:?}").into());
                };
                assert_eq!(
                    moderation,
                    Message::Moderate {
                        revision: 9,
                        subject: SECOND,
                        action: 4,
                        key,
                    }
                );
                reads(&mut played.client, answer)?;
            }

            push(&mut played, 3, DELTA_TYPE_CAST_ROSTER, &roster(vec![FIRST]))?;
            reads(&mut played.client, "Viewers: 1")?;
            press(&mut played.client, "Ban")?;
            reads(&mut played.client, "Select a viewer handle from cast chat")?;
            assert!(played.unread(MODERATE).is_empty(), "a viewer who is gone");
        }
        Ok(())
    })
}
