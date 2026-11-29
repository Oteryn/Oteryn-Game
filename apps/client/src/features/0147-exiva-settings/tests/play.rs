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
enum ExivaReplies {
    Simulated(PlayerList),
    Captured(std::collections::VecDeque<(Vec<u8>, GatedCommandResult)>),
}

struct Peer {
    replies: ExivaReplies,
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
        let list = match &mut self.replies {
            ExivaReplies::Simulated(list) => list,
            ExivaReplies::Captured(replies) => {
                let (expected, reply) = replies.pop_front().ok_or(SessionError::SessionUnusable)?;
                assert_eq!(payload, expected);
                return Ok(reply);
            }
        };
        match payload {
            [6, rest @ ..] => {
                assert_eq!(rest, b"Al");
                list.players.push(([3; 16], "Al".into()));
            }
            [2, rest @ ..] => {
                assert_eq!(rest, &[3; 16]);
                list.players.clear();
            }
            [5] => {}
            _ => return Err(SessionError::SessionUnusable),
        }
        Ok(GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: if payload == [5] {
                list.encode().ok_or(SessionError::SessionUnusable)?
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
                    replies: ExivaReplies::Simulated(PlayerList {
                        modes: 2,
                        players: vec![],
                    }),
                    commands: Arc::clone(&commands),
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
                    vec![vec![5], vec![6, b'A', b'l'], vec![5], remove, vec![5]]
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
#[ignore = "requires the current P17 node capture"]
fn e2e_p17_replays_live_exiva_results() -> Result<(), Error> {
    use crate::play::feature_0115_mail::view::form::FeatureForm;
    use oteryn_session::CommandStatus;

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P17 capture directory absent")?;
    let root = std::path::Path::new(&root);
    use sha2::{Digest, Sha256};
    let binding = std::env::var("E2E_P17_BINDING")?;
    let (binding, fingerprint) = binding
        .rsplit_once(':')
        .ok_or("capture fingerprint absent")?;
    let mut digest = Sha256::new();
    let mut files = std::collections::BTreeMap::new();
    for name in [
        "allowed.bin",
        "denied.bin",
        "expected.txt",
        "refused.bin",
        "removed.bin",
        "retained.bin",
    ] {
        let bytes = std::fs::read(root.join(format!("p17-{name}")))?;
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(&bytes);
        files.insert(name.to_owned(), bytes);
    }
    assert_eq!(
        digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        fingerprint,
        "P17 capture changed"
    );
    let expected = String::from_utf8(
        files
            .remove("expected.txt")
            .ok_or("capture metadata absent")?,
    )?;
    let field = |key: &str| -> Result<&str, Error> {
        expected
            .lines()
            .filter_map(|line| line.split_once('='))
            .find_map(|(name, value)| (name == key).then_some(value))
            .ok_or_else(|| format!("expected line {key} absent").into())
    };
    assert_eq!(field("binding")?, binding);
    let fields: Vec<_> = binding.split(':').collect();
    let [original, deny, allow, refuse, relog, retain, remove] = fields.as_slice() else {
        return Err("expected two sessions and five server sequences".into());
    };
    assert_ne!(original, relog);
    let (deny, allow, refuse) = (
        deny.parse::<u64>()?,
        allow.parse::<u64>()?,
        refuse.parse::<u64>()?,
    );
    let (retain, remove) = (retain.parse::<u64>()?, remove.parse::<u64>()?);
    assert!(0 < deny && deny < allow && allow < refuse);
    assert!(0 < retain && retain < remove);

    let mut result = |name: &str, status, server_sequence| -> Result<GatedCommandResult, Error> {
        let command_id = field(&format!("{name}_command"))?.parse()?;
        assert_ne!(command_id, 0);
        Ok(GatedCommandResult {
            command_id,
            status,
            server_sequence,
            payload: files
                .remove(&format!("{name}.bin"))
                .ok_or("captured reply absent")?,
        })
    };
    let (id_hex, name) = field("player")?
        .split_once(' ')
        .ok_or("missing named entry")?;
    assert_eq!(id_hex.len(), 32);
    let mut id = [0; 16];
    for (index, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&id_hex[index * 2..index * 2 + 2], 16)?;
    }
    let listed = PlayerList {
        modes: 2,
        players: vec![(id, name.to_owned())],
    };
    let denied = result("denied", CommandStatus::Accepted, deny)?;
    let allowed = result("allowed", CommandStatus::Accepted, allow)?;
    assert_eq!(field("refused_status")?, "Rejected");
    let refused = result("refused", CommandStatus::Rejected, refuse)?;
    assert_eq!(refused.payload, [0]);
    let retained = result("retained", CommandStatus::Accepted, retain)?;
    let removed = result("removed", CommandStatus::Accepted, remove)?;
    assert!(denied.command_id < allowed.command_id && allowed.command_id < refused.command_id);
    assert!(retained.command_id < removed.command_id);
    let edit_frame = |name| -> Result<GatedCommandResult, Error> {
        let mut parts = field(name)?.split(':');
        Ok(GatedCommandResult {
            command_id: parts.next().ok_or("missing edit command")?.parse()?,
            server_sequence: parts.next().ok_or("missing edit sequence")?.parse()?,
            status: CommandStatus::Accepted,
            payload: parts.map(str::parse).collect::<Result<_, _>>()?,
        })
    };
    let mode_receipt = edit_frame("mode_receipt")?;
    let empty_list = edit_frame("empty_list")?;
    let add_receipt = edit_frame("add_receipt")?;
    let remove_receipt = edit_frame("remove_receipt")?;
    for receipt in [&mode_receipt, &add_receipt, &remove_receipt] {
        assert_eq!(receipt.payload, [1]);
    }
    for chain in [
        &[&denied, &mode_receipt, &empty_list, &add_receipt, &allowed, &refused][..],
        &[&retained, &remove_receipt, &removed][..],
    ] {
        assert!(chain.windows(2).all(|pair| pair[0].command_id < pair[1].command_id
            && pair[0].server_sequence < pair[1].server_sequence));
    }
    let allowed_bytes = allowed.payload.clone();

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async move {
                let open = NormalizedInputEvent::Key {
                    code: KeyCode::new(8)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control),
                    repeat: false,
                };
                let (link, incoming, outbox) = play_channel();
                let commands = Arc::new(Mutex::new(Vec::new()));
                let peer = Peer {
                    replies: ExivaReplies::Captured([
                        (vec![5], denied),
                        (vec![0, 2], mode_receipt),
                        (vec![5], empty_list),
                        ([&[6][..], listed.players[0].1.as_bytes()].concat(), add_receipt),
                        (vec![5], allowed),
                    ].into()),
                    commands: Arc::clone(&commands),
                };
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                ready(&link, None).await?;
                assert!(link.exiva_input(std::slice::from_ref(&open)));
                ready(&link, Some(0)).await?;
                let form = FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|form| form.title(&link) == "Exiva permissions")
                    .ok_or("native Exiva form is unregistered")?;
                let view = link.feature_form_view(form);
                assert!(view.open && !view.pending);
                assert_eq!(
                    view.text,
                    "[ ] Allow everyone\n[ ] Allow player list\n[ ] Allow own guild\n[ ] Allow own party\n[ ] Allow VIP list\nExiva allow list (0/100)\r\n"
                );
                assert_eq!(
                    link.exiva_panel().list,
                    Some(PlayerList {
                        modes: 0,
                        players: vec![]
                    })
                );
                assert_eq!(
                    panel_text(&link.exiva_panel()),
                    "Exiva allow list (0/100)\r\n"
                );

                link.feature_form_submit(form, 4, Vec::new());
                ready(&link, Some(0)).await?;
                assert_eq!(link.exiva_panel().list, Some(PlayerList { modes: 2, players: vec![] }));
                link.feature_form_submit(form, 1, vec![listed.players[0].1.clone()]);
                ready(&link, Some(1)).await?;
                assert_eq!(link.exiva_panel().list.as_ref(), Some(&listed));
                assert_eq!(
                    panel_text(&link.exiva_panel()),
                    format!("Exiva allow list (1/100)\r\n{}", listed.players[0].1)
                );
                assert_eq!(link.exiva_panel().error, None);
                let listed_text = format!(
                    "1. {}\n[ ] Allow everyone\n[x] Allow player list\n[ ] Allow own guild\n[ ] Allow own party\n[ ] Allow VIP list\nExiva allow list (1/100)\r\n{}",
                    listed.players[0].1, listed.players[0].1
                );
                assert_eq!(link.feature_form_view(form).text, listed_text);

                // Exercise the decoder on a copy of the live panel. Keep malformed
                // bytes outside the session so every replayed reply is from the capture.
                let authoritative = link.exiva_panel();
                let mut bad_mode = allowed_bytes.clone();
                bad_mode[1] = 32;
                for (case, bytes) in [
                    ("out-of-range mode", bad_mode.as_slice()),
                    ("truncated allow list", &allowed_bytes[..allowed_bytes.len() - 1]),
                ] {
                    let mut panel = authoritative.clone();
                    assert!(!panel.apply(bytes), "{case} was accepted");
                    assert_eq!(panel.list, authoritative.list, "{case} changed the list");
                    assert_eq!(panel.error, Some("Exiva request refused; refresh the list"));
                }

                link.exiva_request(vec![0, 32]);
                let panel = link.exiva_panel();
                assert_eq!(panel.error, Some("Enter a valid character name"));
                assert!(!panel.pending);
                assert_eq!(panel.list.as_ref(), Some(&listed));
                assert_eq!(
                    *commands.lock().unwrap_or_else(PoisonError::into_inner),
                    [vec![5], vec![0, 2], vec![5], [&[6][..], listed.players[0].1.as_bytes()].concat(), vec![5]]
                );
                drop(link);
                task.await?;

                let (link, incoming, outbox) = play_channel();
                let peer = Peer {
                    replies: ExivaReplies::Captured(
                        [
                            (vec![5], retained),
                            ([&[2][..], id.as_slice()].concat(), remove_receipt),
                            (vec![5], removed),
                        ].into(),
                    ),
                    commands: Arc::new(Mutex::new(Vec::new())),
                };
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                ready(&link, None).await?;
                assert!(link.exiva_input(std::slice::from_ref(&open)));
                ready(&link, Some(1)).await?;
                assert_eq!(link.exiva_panel().list.as_ref(), Some(&listed));
                assert_eq!(link.exiva_panel().error, None);
                assert_eq!(link.feature_form_view(form).text, listed_text);

                link.feature_form_submit(form, 2, vec![String::new(), "1".into()]);
                ready(&link, Some(0)).await?;
                assert_eq!(
                    link.feature_form_view(form).text,
                    "[ ] Allow everyone\n[x] Allow player list\n[ ] Allow own guild\n[ ] Allow own party\n[ ] Allow VIP list\nExiva allow list (0/100)\r\n"
                );
                assert_eq!(
                    link.exiva_panel().list,
                    Some(PlayerList {
                        modes: 2,
                        players: vec![]
                    })
                );
                assert_eq!(
                    panel_text(&link.exiva_panel()),
                    "Exiva allow list (0/100)\r\n"
                );
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "P17 replay thread panicked")?
}

#[test]
fn exiva_rejects_out_of_range_and_truncated_list_replies() -> Result<(), Error> {
    let listed = PlayerList {
        modes: 2,
        players: vec![([3; 16], "Al".into())],
    };
    let encoded = listed.encode().ok_or("fixture list is valid")?;
    let mut bad_mode = encoded.clone();
    bad_mode[1] = 32;
    for payload in [bad_mode.as_slice(), &encoded[..encoded.len() - 1]] {
        let (link, _, outbox) = play_channel();
        outbox.exiva_result(&GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: encoded.clone(),
        });
        outbox.exiva_result(&GatedCommandResult {
            command_id: 2,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 2,
            payload: payload.to_vec(),
        });
        let panel = link.exiva_panel();
        assert_eq!(panel.list.as_ref(), Some(&listed));
        assert_eq!(panel.error, Some("Exiva request refused; refresh the list"));
    }
    Ok(())
}
