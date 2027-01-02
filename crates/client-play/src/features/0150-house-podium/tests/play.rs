use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::{
    CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
type Error = Box<dyn std::error::Error + Send + Sync>;
type Exchange = (u32, Vec<u8>, CommandStatus, Vec<u8>);
struct Script {
    entries: Mutex<VecDeque<Exchange>>,
    release: tokio::sync::Semaphore,
}
struct Peer {
    exchanges: Arc<Script>,
}
impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 150
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let (kind, payload, status, reply) = self
            .exchanges
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        assert_eq!(command.capability, 150);
        assert_eq!(command.kind, kind);
        assert_eq!(command.payload, payload);
        self.exchanges
            .release
            .acquire()
            .await
            .map_err(|_| SessionError::SessionUnusable)?
            .forget();
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: reply,
        })
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}
async fn ready(link: &PlayLink) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !link.house_podium_panel().selected || link.house_podium_panel().pending {
            tokio::task::yield_now().await;
        }
    })
    .await
    .checked()?;
    Ok(())
}
async fn send(
    link: &PlayLink,
    exchanges: &Arc<Script>,
    intent: Intent,
    kind: u32,
    payload: Vec<u8>,
    status: CommandStatus,
    reply: Vec<u8>,
) -> Result<(), Error> {
    exchanges
        .entries
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back((kind, payload, status, reply));
    link.house_podium_request(intent);
    assert!(link.house_podium_panel().pending);
    // A second click before a response must not produce another command.
    link.house_podium_request(intent);
    exchanges.release.add_permits(1);
    ready(link).await.checked()?;
    assert!(
        exchanges
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    Ok(())
}
#[test]
fn cp01_house_podium_scenario() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new().checked()?;
            runtime
                .block_on(async {
                    let exchanges = Arc::new(Script {
                        entries: Mutex::new(VecDeque::new()),
                        release: tokio::sync::Semaphore::new(0),
                    });
                    let (link, mut incoming, outbox) = play_channel();
                    link.house_podium_request(Intent::Refresh);
                    assert!(!link.house_podium_panel().pending);
                    assert!(incoming.try_recv().is_err());
                    let task = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        incoming,
                        outbox,
                    ));
                    ready(&link).await.checked()?;
                    let event = oteryn_input_actions::NormalizedInputEvent::Key {
                        code: oteryn_input_actions::KeyCode::new(19).checked()?,
                        state: oteryn_input_actions::ButtonState::Pressed,
                        modifiers: oteryn_input_actions::Modifiers::one(
                            oteryn_input_actions::Modifier::Control,
                        )
                        .with(oteryn_input_actions::Modifier::Alt),
                        repeat: false,
                    };
                    assert!(link.house_podium_input(&[event]));
                    assert!(link.house_podium_panel().open);

                    link.house_podium_edit(0, ID.into());
                    link.house_podium_request(Intent::Set);
                    assert!(!link.house_podium_panel().pending);
                    send(
                        &link,
                        &exchanges,
                        Intent::Refresh,
                        174,
                        ITEM.to_vec(),
                        CommandStatus::Accepted,
                        vec![0],
                    )
                    .await
                    .checked()?;
                    assert_eq!(link.house_podium_panel().revision, Some(0));
                    for (i, value) in [(1, "1"), (2, "2"), (3, "citizen")] {
                        link.house_podium_edit(i, value.into());
                    }
                    for (kind, looks, object) in [
                        (1, [128, 136], false),
                        (2, [368, 368], false),
                        (3, [2122, 2122], true),
                    ] {
                        assert!(link.house_podium_choose_display(kind, 1));
                        let preview = wire::preview::Request {
                            display_kind: kind,
                            direction: 1,
                            key: "citizen".into(),
                        };
                        let artwork = wire::preview::Artwork {
                            object,
                            direction: 1,
                            looks,
                        };
                        send(
                            &link,
                            &exchanges,
                            Intent::Preview,
                            wire::preview::COMMAND_PREVIEW,
                            preview.encode().ok_or("preview request")?,
                            CommandStatus::Accepted,
                            wire::preview::Artwork::encode(Some(artwork)).ok_or("preview reply")?,
                        )
                        .await?;
                        assert_eq!(link.house_podium_panel().artwork, Some(artwork));
                        assert_eq!(
                            link.house_podium_panel().revision,
                            Some(0),
                            "preview cannot mutate the podium"
                        );
                    }
                    assert!(link.house_podium_choose_display(1, 2));
                    assert!(link.house_podium_panel().artwork.is_none());
                    let set = wire::SetRequest {
                        item: ITEM,
                        expected_revision: 0,
                        display_kind: 1,
                        direction: 2,
                        key: "citizen".into(),
                    }
                    .encode()
                    .ok_or("set encode")
                    .checked()?;
                    send(
                        &link,
                        &exchanges,
                        Intent::Set,
                        175,
                        set,
                        CommandStatus::Accepted,
                        wire::SetResult::Accepted { revision: 7 }.encode(),
                    )
                    .await
                    .checked()?;
                    assert_eq!(link.house_podium_panel().revision, Some(7));
                    let projection = wire::Projection {
                        podium_kind: 1,
                        display_kind: 1,
                        direction: 2,
                        revision: 7,
                        key: "citizen".into(),
                    };
                    send(
                        &link,
                        &exchanges,
                        Intent::Projection,
                        176,
                        ITEM.to_vec(),
                        CommandStatus::DuplicateReplay,
                        wire::Projection::encode(Some(&projection))
                            .ok_or("projection encode")
                            .checked()?,
                    )
                    .await
                    .checked()?;
                    assert!(link.house_podium_panel().projection.contains("citizen"));
                    assert!(link.house_podium_panel().projection.contains("facing south"));
                    send(
                        &link,
                        &exchanges,
                        Intent::Refresh,
                        174,
                        ITEM.to_vec(),
                        CommandStatus::Rejected,
                        vec![],
                    )
                    .await?;
                    let panel = link.house_podium_panel();
                    assert!(panel.projection.is_empty());
                    assert!(panel.summary.is_empty());
                    assert!(panel.loaded_item.is_empty());
                    assert_eq!(panel.revision, None);
                    assert_eq!(panel.flags, wire::DisplayFlags::default());
                    assert!(panel.feedback.contains("No path to that tile"));
                    link.house_podium_edit(0, "00000000-0000-7000-8000-000000000002".into());
                    link.house_podium_request(Intent::Set);
                    assert!(!link.house_podium_panel().pending);
                    assert!(link.house_podium_panel().feedback.contains("Refresh"));
                    link.house_podium_edit(0, ID.into());
                    send(
                        &link,
                        &exchanges,
                        Intent::Refresh,
                        174,
                        ITEM.to_vec(),
                        CommandStatus::Accepted,
                        wire::Projection::encode(Some(&projection))
                            .ok_or("projection encode")
                            .checked()?,
                    )
                    .await
                    .checked()?;
                    let set = wire::SetRequest {
                        item: ITEM,
                        expected_revision: 7,
                        display_kind: 1,
                        direction: 2,
                        key: "citizen".into(),
                    }
                    .encode()
                    .ok_or("set encode")
                    .checked()?;
                    send(
                        &link,
                        &exchanges,
                        Intent::Set,
                        175,
                        set,
                        CommandStatus::Accepted,
                        wire::SetResult::Refused(wire::SetRefusal::Changed).encode(),
                    )
                    .await
                    .checked()?;
                    assert_eq!(link.house_podium_panel().revision, None);
                    send(
                        &link,
                        &exchanges,
                        Intent::Refresh,
                        174,
                        ITEM.to_vec(),
                        CommandStatus::Accepted,
                        vec![1],
                    )
                    .await
                    .checked()?;
                    assert!(link.house_podium_panel().feedback.contains("Invalid"));
                    send(
                        &link,
                        &exchanges,
                        Intent::Projection,
                        176,
                        ITEM.to_vec(),
                        CommandStatus::Rejected,
                        vec![0],
                    )
                    .await
                    .checked()?;
                    assert!(link.house_podium_panel().feedback.contains("refused"));

                    drop(link);
                    task.await.checked()?;
                    Ok::<(), Error>(())
                })
                .checked()?
                .checked()?;
            Ok(())
        })
        .checked()?
        .join()
        .map_err(|_| "scenario thread failed")
        .checked()?
}

use oteryn_client_ui::house_podium::Intent;
use oteryn_session::property_services::house_podium as wire;
const ID: &str = "00000000-0000-7000-8000-000000000001";
const ITEM: [u8; 16] = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];

trait Checked<T> {
    fn checked(self) -> Result<T, Error>;
}
impl<T, E: std::fmt::Debug> Checked<T> for Result<T, E> {
    fn checked(self) -> Result<T, Error> {
        self.map_err(|error| format!("{error:?}").into())
    }
}

#[test]
fn podium_creature_selection_uses_the_existing_wire_and_creature_preview()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut receiver, _) = play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        let p = &mut mailbox.properties.house_podium;
        p.selected = true;
        p.fields = [
            ID.into(),
            "3".into(),
            "2".into(),
            "oteryn:creature.dragon".into(),
        ];
        p.loaded_item = ID.into();
        p.revision = Some(38);
    }
    link.house_podium_request(Intent::Set);
    let crate::combat_input::PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("podium command missing".into());
    };
    let request = wire::SetRequest::decode(&command.payload).ok_or("podium wire")?;
    assert_eq!((command.capability, command.kind), (150, 175));
    assert_eq!(request.display_kind, 3);
    assert_eq!(request.key, "oteryn:creature.dragon");
    assert!(
        oteryn_client_ui::house_podium::panel_text(&link.house_podium_panel())
            .contains("Preview: creature oteryn:creature.dragon facing south")
    );
    Ok(())
}

#[test]
fn podium_creature_selector_updates_the_real_panel_without_sending()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, _) = crate::play::play_channel();
    link.house_podium_edit(3, "oteryn:creature.test".into());
    assert!(link.house_podium_choose_display(3, 2));
    let panel = link.house_podium_panel();
    assert_eq!(panel.fields[1], "3");
    assert_eq!(panel.fields[2], "2");
    assert!(oteryn_client_ui::house_podium::panel_text(&panel).contains("creature"));
    assert!(!link.house_podium_choose_display(4, 0));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn c0489_podium_set_carries_the_flags_only_when_selected() -> Result<(), Box<dyn std::error::Error>>
{
    for flagged in [false, true] {
        let (link, mut receiver, _) = play_channel();
        {
            let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
            let p = &mut mailbox.properties.house_podium;
            p.selected = true;
            p.flagged = flagged;
            p.fields = [ID.into(), "1".into(), "2".into(), "citizen".into()];
            p.loaded_item = ID.into();
            p.revision = Some(5);
        }
        assert_eq!(
            link.house_podium_toggle(oteryn_client_ui::house_podium_flags::Part::Mount),
            flagged
        );
        link.house_podium_request(Intent::Set);
        let crate::combat_input::PlayCommand::Feature(command) = receiver.try_recv()? else {
            return Err("podium command missing".into());
        };
        let (request, flags) =
            wire::SetRequest::decode_selected(flagged, &command.payload).ok_or("podium wire")?;
        assert_eq!(request.key, "citizen");
        assert_eq!(
            flags,
            flagged.then_some(wire::DisplayFlags {
                show_platform: true,
                show_outfit: true,
                show_mount: false,
            })
        );
        assert_eq!(command.payload.len(), 34 + if flagged { 3 } else { 0 });
    }
    Ok(())
}

fn mount_projection(appearance: Option<wire::RenownAppearance>) -> Result<Vec<u8>, Error> {
    wire::FullProjection::encode(Some(wire::FullProjection {
        display: wire::Projection {
            podium_kind: 1, display_kind: 2, direction: 2, revision: 7,
            key: "oteryn:mount.widow_queen".into(),
        },
        flags: wire::DisplayFlags { show_platform: false, show_outfit: false, show_mount: true },
        renown: appearance,
    })).ok_or_else(|| "mount projection".into())
}

fn loaded_mount(
    link: &PlayLink,
    incoming: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    outbox: &crate::play::Outbox,
) -> Result<(), Error> {
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.properties.house_podium.selected = true;
        mailbox.properties.house_podium.flagged = true;
        mailbox.properties.house_podium.full = true;
    }
    link.house_podium_edit(0, ID.into());
    link.house_podium_open();
    link.house_podium_request(Intent::Refresh);
    let crate::combat_input::PlayCommand::Feature(query) = incoming.try_recv()? else {
        return Err("podium query".into());
    };
    assert_eq!(query.kind, wire::COMMAND_QUERY);
    outbox.properties_result(&query, &GatedCommandResult {
        command_id: 1, server_sequence: 1, status: CommandStatus::Accepted,
        payload: mount_projection(Some(wire::RenownAppearance {
            outfit_sex: None, addons: 0, illuminated: true, mount_key: None,
        }))?,
    });
    assert_eq!(link.house_podium_panel().appearance[2], "1");
    Ok(())
}

fn check_blank_mount(command: crate::combat_input::PlayCommand) -> Result<(), Error> {
    let crate::combat_input::PlayCommand::Feature(set) = command else {
        return Err("podium SET".into());
    };
    assert_eq!((set.capability, set.kind), (150, wire::COMMAND_SET));
    let (request, flags, appearance) = wire::SetRequest::decode_full(&set.payload)
        .ok_or("a cleared loaded mount must send full SET")?;
    assert_eq!((request.item, request.expected_revision, request.display_kind, request.direction),
        (ITEM, 7, 2, 2));
    assert_eq!(request.key, "oteryn:mount.widow_queen");
    assert_eq!(flags, wire::DisplayFlags { show_platform: false, show_outfit: false, show_mount: true });
    assert_eq!(appearance, wire::RenownAppearance {
        outfit_sex: None, addons: 0, illuminated: false, mount_key: None,
    });
    Ok(())
}

#[test]
fn podium_play_link_blank_lit_mount_sends_full_set() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    loaded_mount(&link, &mut commands, &outbox)?;
    for index in 4..8 { link.house_podium_edit(index, String::new()); }
    link.house_podium_request(Intent::Set);
    check_blank_mount(commands.try_recv()?)
}

#[test]
fn podium_direct_form_submit_blank_lit_mount_sends_full_set() -> Result<(), Error> {
    use crate::play::feature_0115_mail::view::form::FeatureForm;
    let (link, mut commands, outbox) = play_channel();
    loaded_mount(&link, &mut commands, &outbox)?;
    let form = FeatureForm::all().iter().copied().find(|form| form.title(&link) == "House podium")
        .ok_or("podium form")?;
    let mut draft = link.feature_form_view(form).fields;
    draft[4..].fill(String::new());
    link.feature_form_submit(form, 2, draft);
    check_blank_mount(commands.try_recv()?)
}

#[test]
fn podium_send_failure_keeps_loaded_baseline() -> Result<(), Error> {
    let (mut link, mut commands, outbox) = play_channel();
    loaded_mount(&link, &mut commands, &outbox)?;
    for index in 4..8 { link.house_podium_edit(index, String::new()); }
    commands.close();
    link.house_podium_request(Intent::Set);
    assert!(!link.house_podium_panel().pending);
    assert_eq!(link.house_podium_panel().revision, Some(7));
    assert_eq!(link.house_podium_panel().feedback, "The session has ended");
    let (commands, mut incoming) = tokio::sync::mpsc::unbounded_channel();
    link.commands = commands;
    link.house_podium_request(Intent::Set);
    check_blank_mount(incoming.try_recv()?)
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_podium_formats(&self, selected: bool, full: bool, flagged: bool) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        let podium = &mut mailbox.properties.house_podium;
        podium.selected = selected;
        podium.full = full;
        podium.flagged = flagged;
    }
}

#[test]
fn the_list_of_podiums_starts_again_after_the_furniture_window() -> Result<(), Error> {
    use oteryn_client_ui::house_podium::Listing;
    let (link, mut commands, _outbox) = play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        let properties = &mut mailbox.properties;
        properties.house_furniture_wrap.selected = true;
        properties.house_furniture_wrap.open = true;
        properties.house_podium.open = true;
        properties.house_podium.listing = Listing::Reading;
        properties.house_podium.podiums = vec![([1; 16], "podium".into())];
    }
    link.pump_podium_list();
    let panel = link.house_podium_panel();
    assert_eq!((panel.listing, panel.podiums), (Listing::Due, Vec::new()));
    assert!(commands.try_recv().is_err(), "the furniture window goes first");
    crate::play::mailbox::lock(&link.mailbox)
        .properties
        .house_furniture_wrap
        .open = false;
    link.pump_podium_list();
    assert!(commands.try_recv().is_ok(), "the first page is asked for again");
    assert_eq!(link.house_podium_panel().listing, Listing::Reading);
    Ok(())
}
