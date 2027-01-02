use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_ui::exiva_settings::{PlayerList, panel_text};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
type Error = Box<dyn std::error::Error + Send + Sync>;
struct Peer {
    list: PlayerList,
    refuse_refresh: bool,
    silent_refresh: bool,
    commands: Arc<Mutex<Vec<Vec<u8>>>>,
}
impl Stepper for Peer {
    fn exiva_selected(&self) -> bool {
        true
    }
    async fn exiva(&mut self, payload: &[u8]) -> Result<GatedCommandResult, SessionError> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(payload.to_vec());
        match payload {
            [6, rest @ ..] => {
                assert_eq!(rest, b"Al");
                self.list.players.push(([3; 16], "Al".into()));
            }
            [2, rest @ ..] => {
                assert_eq!(rest, &[3; 16]);
                self.list.players.clear();
            }
            [5] if self.silent_refresh => {
                return Err(SessionError::LogoutInterrupted { sent: true });
            }
            [5] | [7] => {}
            _ => return Err(SessionError::SessionUnusable),
        }
        Ok(GatedCommandResult {
            command_id: 1,
            status: if payload == [7] || self.refuse_refresh && payload == [5] {
                oteryn_session::CommandStatus::Rejected
            } else {
                oteryn_session::CommandStatus::Accepted
            },
            server_sequence: 1,
            payload: if payload == [5] {
                self.list.encode().ok_or(SessionError::SessionUnusable)?
            } else {
                vec![1]
            },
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
async fn ready(link: &PlayLink, count: Option<usize>) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let panel = link.exiva_panel();
            if panel.selected
                && !panel.pending
                && count.is_none_or(|n| panel.list.as_ref().is_some_and(|l| l.players.len() == n))
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}
#[test]
fn exiva_native_input_runs_edits_and_server_refresh_through_the_session_queue() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let commands = Arc::new(Mutex::new(Vec::new()));
                let peer = Peer {
                    list: PlayerList {
                        modes: 2,
                        players: vec![],
                    },
                    commands: Arc::clone(&commands),
                    refuse_refresh: false,
                    silent_refresh: false,
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                ready(&link, None).await?;
                let open = NormalizedInputEvent::Key {
                    code: KeyCode::new(8)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control),
                    repeat: false,
                };
                assert!(link.exiva_input(&[open]));
                ready(&link, Some(0)).await?;
                assert!(link.exiva_panel().open);
                link.exiva_request(vec![6, b'A', b'l']);
                ready(&link, Some(1)).await?;
                assert!(panel_text(&link.exiva_panel()).contains("Al"));
                let mut remove = vec![2];
                remove.extend([3; 16]);
                link.exiva_request(remove.clone());
                ready(&link, Some(0)).await?;
                assert_eq!(
                    *commands.lock().unwrap_or_else(PoisonError::into_inner),
                    vec![
                        vec![5],
                        vec![7],
                        vec![6, b'A', b'l'],
                        vec![5],
                        remove,
                        vec![5]
                    ]
                );
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Exiva UI test thread panicked")?
}

#[test]
fn exiva_form_rejects_overlong_name_without_sending_prefix() {
    let (link, mut incoming, outbox) = play_channel();
    outbox.exiva_initialize(true);
    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
    mailbox.exiva.list = Some(PlayerList {
        modes: 0,
        players: vec![],
    });
    drop(mailbox);
    let form = crate::play::feature_0147_exiva_settings::view::form(&link);
    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
    (form.submit)(&mut mailbox, &link.commands, 1, vec!["A".repeat(30)]);
    assert!(incoming.try_recv().is_err());
    assert!(!mailbox.exiva.pending);
    assert_eq!(mailbox.exiva.error, Some("Enter a valid character name"));
}

#[test]
fn exiva_edit_acknowledged_when_list_refresh_is_refused() -> Result<(), Error> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        let original = PlayerList {
            modes: 2,
            players: vec![],
        };
        let mut peer = Peer {
            list: original.clone(),
            commands: Arc::default(),
            refuse_refresh: false,
            silent_refresh: false,
        };
        let (link, _incoming, outbox) = play_channel();
        outbox.exiva_initialize(true);
        outbox.exiva_run(&mut peer, &[5]).await?;
        link.exiva_request(vec![6, b'A', b'l']);
        peer.refuse_refresh = true;
        outbox.exiva_run(&mut peer, &[6, b'A', b'l']).await?;
        assert_eq!(peer.list.players.len(), 1);
        let panel = link.exiva_panel();
        assert!(!panel.pending);
        assert!(panel.list.is_none());
        assert_eq!(panel.error, Some("Exiva settings saved; refresh the list"));
        Ok(())
    })?
}

#[test]
fn an_unanswered_refresh_keeps_the_confirmed_edit() -> Result<(), Error> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        let mut peer = Peer {
            list: PlayerList {
                modes: 2,
                players: vec![],
            },
            commands: Arc::default(),
            refuse_refresh: false,
            silent_refresh: true,
        };
        let (link, _incoming, outbox) = play_channel();
        outbox.exiva_initialize(true);
        crate::play::mailbox::lock(&link.mailbox).exiva.pending = true;
        outbox.exiva_run(&mut peer, &[6, b'A', b'l']).await?;
        let panel = link.exiva_panel();
        assert!(!panel.pending);
        assert_eq!(panel.error, Some("Exiva settings saved; refresh the list"));
        Ok(())
    })?
}

#[test]
fn an_unanswered_name_leaves_the_names_behind_it_waiting() {
    let (link, _incoming, outbox) = play_channel();
    outbox.exiva_initialize(true);
    {
        let panel = &mut crate::play::mailbox::lock(&link.mailbox).exiva;
        panel.pending = true;
        panel.adding = vec!["Al".into(), "Bo".into()];
    }
    let lost = |name: &[u8]| {
        let payload = [&[6][..], name].concat();
        outbox.settle_interrupted(crate::combat_input::PlayCommand::Exiva(payload), true);
    };
    lost(b"Al");
    let panel = link.exiva_panel();
    assert!(panel.pending, "the second name still waits for its answer");
    assert_eq!(panel.adding, ["Bo"]);
    assert!(panel.error.is_some(), "the player is not told");
    lost(b"Bo");
    let panel = link.exiva_panel();
    assert!(!panel.pending && panel.adding.is_empty());
}

#[test]
fn a_guild_goes_on_the_list_by_name_and_comes_off_by_its_row() -> Result<(), Error> {
    let (link, mut incoming, outbox) = play_channel();
    outbox.exiva_initialize(true);
    let list = |players| PlayerList { modes: 0, players };
    crate::play::mailbox::lock(&link.mailbox).exiva.list = Some(list(vec![]));
    let mut guilds = list(vec![([7; 16], "Black Thorn".into())])
        .encode()
        .ok_or("no reply")?;
    guilds[0] = 3;
    let form = crate::play::feature_0147_exiva_settings::view::form(&link);
    let mut press = |action, values: [&str; 5]| {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.exiva.pending = false;
        (form.submit)(
            &mut mailbox,
            &link.commands,
            action,
            values.map(str::to_owned).to_vec(),
        );
        match incoming.try_recv() {
            Ok(crate::combat_input::PlayCommand::Exiva(payload)) => Some(payload),
            _ => None,
        }
    };
    assert_eq!(
        press(4, ["", "", "", "Black Thorn", ""]),
        Some([&[8][..], b"Black Thorn"].concat())
    );
    assert_eq!(press(5, ["", "", "", "Black Thorn", ""]), None);
    assert!(
        crate::play::mailbox::lock(&link.mailbox)
            .exiva
            .apply(&guilds)
    );
    assert_eq!(
        press(5, ["", "", "", "black thorn", ""]),
        Some([&[4][..], &[7; 16]].concat())
    );
    assert_eq!(press(3, ["", "", "", "", "1"]), Some(vec![9, 1]));
    let panel = link.exiva_panel();
    assert!(panel.list.is_some_and(|list| list.players.is_empty()));
    Ok(())
}
