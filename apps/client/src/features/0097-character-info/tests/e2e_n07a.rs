//! N07a replay: server CHARACTER_INFO replies (QuerySelf, accepted Select, refused Select of an
//! unearned title, follow-up QuerySelf) applied by the production `command` and `apply` in
//! `protocol.rs`, which populate the Cyclopedia title selector through `apply_title_reply` and
//! `title_rows` in `crates/client-ui/src/features/0097-character-info/state/titles.rs`.
use super::*;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::character_info::{OwnTitles, TitleFilter, title_rows};

type Error = Box<dyn std::error::Error>;

struct Captured {
    query: Vec<u8>,
    select: Vec<u8>,
    after: Vec<u8>,
    expected: String,
}

/// The documented CHARACTER-INFO-1 layouts, used only when no capture is present.
fn fixture() -> Captured {
    let mut query = vec![0];
    for value in [37i64, 120_500, 4, 6, 12, 3, 1, 0] {
        query.extend(value.to_le_bytes());
    }
    query.extend([0, 0, 0, 0, 2, 1, 2, 0]);
    let mut after = query.clone();
    let last = after.len() - 1;
    after[last] = 1;
    let mut select = vec![3];
    select.extend(7u64.to_le_bytes());
    Captured {
        query,
        select,
        after,
        expected: "earned=1,2\nselected_before=0\nselect_title=1\nselect_revision=7\nrefused_title=3\nrefused_status=Rejected\nselected_after=1\n".into(),
    }
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn title(id: &str) -> Result<Option<wire::CharacterTitle>, Error> {
    let id: u8 = id.parse()?;
    Ok(if id == 0 {
        None
    } else {
        Some(wire::CharacterTitle::from_id(id).ok_or("unknown title id")?)
    })
}

fn earned(expected: &str) -> Result<Vec<wire::CharacterTitle>, Error> {
    value(expected, "earned")?
        .split(',')
        .filter(|id| !id.is_empty())
        .map(|id| title(id)?.ok_or_else(|| "zero earned id".into()))
        .collect()
}

fn pend(panel: &mut Panel, intent: Intent) -> Result<FeatureCommand, Error> {
    let command = command(panel, intent)?;
    panel.pending = true;
    panel.pending_kind = command.kind;
    Ok(command)
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        status,
        server_sequence: 1,
        payload: payload.to_vec(),
    }
}

#[test]
fn character_info_title_selector_fixture() -> Result<(), Error> {
    let captured = fixture();
    let e = captured.expected.as_str();
    let owned = earned(e)?;
    let selected_before = title(value(e, "selected_before")?)?;
    let chosen = title(value(e, "select_title")?)?;
    let mut panel = Panel {
        selected: true,
        fields: ["0".into(), "1".into(), String::new(), String::new()],
        ..Panel::default()
    };

    // The selector opens with a one-row self query; the reply fills the ownership list.
    let query = pend(&mut panel, Intent::Query)?;
    assert_eq!(query.payload, [0, 0, 0, 1]);
    apply(&mut panel, &query, &result(CommandStatus::Accepted, &captured.query));
    assert_eq!(panel.feedback, "Character information updated");
    assert_eq!(
        panel.own_titles,
        Some(OwnTitles {
            earned: owned.clone(),
            selected: selected_before
        })
    );
    panel.title_filter = TitleFilter::Earned;
    let rows = title_rows(&panel);
    assert_eq!(rows.len(), owned.len());
    assert!(rows.iter().all(|row| row.earned && owned.contains(&row.title)));
    assert_eq!(
        rows.iter().filter(|row| row.selected).map(|row| row.title).next(),
        selected_before
    );
    panel.title_filter = TitleFilter::Locked;
    assert_eq!(
        title_rows(&panel).len(),
        wire::CharacterTitle::ALL.len() - owned.len()
    );

    // Selecting an earned title (or clearing the selection) is accepted and moves the marker.
    panel.fields[3] = value(e, "select_title")?.to_owned();
    let select = pend(&mut panel, Intent::Select)?;
    assert_eq!(select.payload, [3, value(e, "select_title")?.parse()?]);
    apply(&mut panel, &select, &result(CommandStatus::Accepted, &captured.select));
    assert_eq!(panel.feedback, "Character information updated");
    assert_eq!(
        panel.summary,
        format!(
            "Selected title: {}; revision {}",
            chosen.map_or("None", wire::CharacterTitle::name),
            value(e, "select_revision")?
        )
    );
    assert_eq!(
        panel.own_titles,
        Some(OwnTitles {
            earned: owned.clone(),
            selected: chosen
        })
    );
    panel.title_filter = TitleFilter::Earned;
    assert_eq!(
        title_rows(&panel).iter().filter(|row| row.selected).map(|row| row.title).next(),
        chosen
    );

    // The server refuses an unearned title: the ownership list and the summary stay.
    let (own, summary) = (panel.own_titles.clone(), panel.summary.clone());
    panel.fields[3] = value(e, "refused_title")?.to_owned();
    let refused = pend(&mut panel, Intent::Select)?;
    assert_eq!(refused.payload, [3, value(e, "refused_title")?.parse()?]);
    assert_eq!(value(e, "refused_status")?, "Rejected");
    apply(&mut panel, &refused, &result(CommandStatus::Rejected, &[]));
    assert_eq!(panel.feedback, "The server refused the request");
    assert_eq!((panel.own_titles.clone(), panel.summary.clone()), (own.clone(), summary));
    assert!(!panel.pending);

    // The follow-up query reports the selection the server stored.
    let query = pend(&mut panel, Intent::Query)?;
    apply(&mut panel, &query, &result(CommandStatus::Accepted, &captured.after));
    assert_eq!(
        panel.own_titles,
        Some(OwnTitles {
            earned: owned,
            selected: title(value(e, "selected_after")?)?
        })
    );
    let after = title(value(e, "selected_after")?)?;
    assert!(panel.summary.ends_with(&format!(
        "\r\nSelected: {}",
        after.map_or("None", wire::CharacterTitle::name)
    )));

    // A truncated Select reply is refused and neither the ownership list nor the summary change.
    let (own, summary) = (panel.own_titles.clone(), panel.summary.clone());
    panel.fields[3] = value(e, "select_title")?.to_owned();
    let select = pend(&mut panel, Intent::Select)?;
    let cut = &captured.select[..captured.select.len() - 1];
    apply(&mut panel, &select, &result(CommandStatus::Accepted, cut));
    assert_eq!(panel.feedback, "Invalid character information reply");
    assert_eq!((panel.own_titles, panel.summary), (own, summary));
    Ok(())
}

type LiveFrame = (String, u64, u64, u8, Vec<u8>);
type LiveError = Box<dyn std::error::Error + Send + Sync>;

struct CapturedTitleSession {
    replies: std::collections::VecDeque<(Vec<u8>, GatedCommandResult)>,
    delivered: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl crate::play::Stepper for CapturedTitleSession {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == wire::CAPABILITY_CHARACTER_INFO_V1
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, oteryn_session::SessionError> {
        let (request, result) = self
            .replies
            .pop_front()
            .ok_or(oteryn_session::SessionError::SessionUnusable)?;
        assert_eq!(command.capability, wire::CAPABILITY_CHARACTER_INFO_V1);
        assert_eq!(command.kind, wire::COMMAND_TYPE_CHARACTER_INFO);
        assert_eq!(command.payload, request);
        self.delivered.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(result)
    }

    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
}

async fn replay_title_session(frames: &[LiveFrame], fresh: bool) -> Result<(), LiveError> {
    use crate::play::feature_0115_mail::view::form::FeatureForm;
    use crate::play::{play_channel, run_session};
    use std::time::Duration;

    let replies = frames
        .iter()
        .enumerate()
        .map(|(index, (_, id, sequence, captured_status, payload))| {
            let status = if index == 3 {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            };
            assert_eq!(*captured_status, status as u8);
            let request = match index {
                1 => vec![3, 42],
                3 => vec![3, 1],
                _ => vec![0, 0, 0, 1],
            };
            (
                request,
                GatedCommandResult {
                    command_id: *id,
                    server_sequence: *sequence,
                    status,
                    payload: payload.clone(),
                },
            )
        })
        .collect();
    let (link, commands, outbox) = play_channel();
    let titles = *FeatureForm::all()
        .iter()
        .find(|form| form.title(&link).starts_with("Character titles"))
        .ok_or("missing shipped Character titles form")?;
    let info = *FeatureForm::all()
        .iter()
        .find(|form| form.title(&link) == "Character information")
        .ok_or("missing shipped Character information form")?;
    let delivered = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let task = tokio::spawn(run_session(
        CapturedTitleSession { replies, delivered: delivered.clone() },
        commands,
        outbox,
    ));

    let result = tokio::time::timeout(Duration::from_secs(5), async {
        while !link.character_info_panel().selected {
            tokio::task::yield_now().await;
        }
        assert!(!link.feature_form_view(titles).open);
        for index in 0..frames.len() {
            match index {
                0 => link.character_titles_open(),
                1 => {
                    link.feature_form_submit(titles, 3, vec![String::new(), "2".into(), "1".into()])
                }
                3 => {
                    // The titles window prevents choosing a locked title. The shipped generic
                    // Character information form also exposes Select by title id.
                    link.character_info_open();
                    link.feature_form_submit(
                        info,
                        4,
                        vec!["0".into(), "1".into(), String::new(), "1".into()],
                    );
                }
                _ => link.feature_form_submit(titles, 1, vec![String::new(), "2".into()]),
            }
            while link.feature_form_view(titles).pending {
                tokio::task::yield_now().await;
            }
            assert_eq!(delivered.load(std::sync::atomic::Ordering::Relaxed), index + 1);
            let view = link.feature_form_view(titles);
            assert!(view.open && !view.pending);
            let feedback = if index == 3 {
                "The server refused the request"
            } else {
                "Character information updated"
            };
            link.feature_form_submit(titles, 0, vec![String::new(), "2".into()]);
            let expected = if index == 0 && !fresh {
                format!("None\n{feedback}\n1. Trolltrasher — Earned")
            } else {
                format!("Trolltrasher\n{feedback}\n1. Trolltrasher — Earned — Selected")
            };
            assert_eq!(link.feature_form_view(titles).text, expected);
            let own = link
                .character_info_panel()
                .own_titles
                .ok_or("missing live title list")?;
            assert_eq!(own.earned, [wire::CharacterTitle::Trolltrasher]);
        }
        Ok::<_, LiveError>(())
    })
    .await;
    task.abort();
    let stopped = task.await;
    if let Err(error) = stopped {
        if !error.is_cancelled() {
            return Err(error.into());
        }
    }
    result?
}

#[test]
#[ignore = "requires a fresh, session-bound node-boot capture"]
fn e2e_n07a_replays_title_ownership_selection_and_refusal() -> Result<(), LiveError> {
    use sha2::{Digest, Sha256};

    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let sessions = std::env::var("N07A_LIVE_SESSIONS")?;
    let digest = std::env::var("N07A_CAPTURE_SHA256")?;
    let (session, relog) = sessions
        .split_once(' ')
        .ok_or("missing captured session pair")?;
    assert_ne!(session, relog);
    let bytes = std::fs::read(std::path::Path::new(&directory).join("n07a-wire.json"))?;
    let actual: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(actual, digest);
    let frames: [LiveFrame; 6] = serde_json::from_slice(&bytes)?;
    for (index, (owner, command_id, sequence, _, _)) in frames.iter().enumerate() {
        assert_eq!(owner, if index == 5 { relog } else { session });
        assert!(*command_id != 0 && *sequence != 0);
        if (1..5).contains(&index) {
            assert_eq!(frames[index - 1].1.checked_add(1), Some(*command_id));
            assert!(*sequence > frames[index - 1].2);
        }
    }

    std::thread::Builder::new().stack_size(64 << 20)
        .spawn(move || -> Result<(), LiveError> {
            tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
                replay_title_session(&frames[..5], false).await?;
                replay_title_session(&frames[5..], true).await?;
                let (_, _, _, _, payload) = &frames[3];
                assert_eq!(
                    oteryn_session::property_services::character_info::decode_ineligible_title(payload),
                    Some(wire::CharacterTitle::AdeptArmorer),
                );
                Ok(())
            })
        })?
        .join().map_err(|_| "native title replay panicked")??;
    eprintln!("N07A_LIVE_REPLAY session={session} relog={relog} sha256={digest}");
    Ok(())
}
