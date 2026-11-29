//! P12a replay: server CHARACTER_INFO replies (QuerySelf, then the refused Select of an unearned
//! title) applied by the production `command` and `apply` in `protocol.rs`.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, feature_0115_mail::view::form::FeatureForm, mailbox::lock};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::character_info::{OwnTitles, TitleFilter, title_rows};

type Error = Box<dyn std::error::Error>;

struct Captured {
    initial: Vec<u8>,
    select: Vec<u8>,
    same: Vec<u8>,
    query: Vec<u8>,
    after: Vec<u8>,
    refused: Vec<u8>,
    expected: String,
}

fn captured(path: &std::path::Path) -> Result<Captured, Error> {
    Ok(Captured {
        initial: std::fs::read(path.join("p12a-initial.bin"))?,
        select: std::fs::read(path.join("p12a-select.bin"))?,
        same: std::fs::read(path.join("p12a-same.bin"))?,
        query: std::fs::read(path.join("p12a-query.bin"))?,
        after: std::fs::read(path.join("p12a-query-after.bin"))?,
        refused: std::fs::read(path.join("p12a-refused.bin"))?,
        expected: std::fs::read_to_string(path.join("p12a-expected.txt"))?,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn title_name(id: u8) -> Result<&'static str, Error> {
    Ok(wire::CharacterTitle::from_id(id)
        .ok_or("unknown title id")?
        .name())
}

/// The summary text the player must see, composed from the server-observed values.
fn visible(e: &str) -> Result<String, Error> {
    let v: Vec<&str> = value(e, "values")?.split(',').collect();
    let earned: Vec<&str> = value(e, "earned")?
        .split(',')
        .filter(|s| !s.is_empty())
        .collect();
    let names = earned
        .iter()
        .map(|id| title_name(id.parse()?))
        .collect::<Result<Vec<_>, Error>>()?
        .join(", ");
    let selected = match value(e, "selected")? {
        "0" => "None",
        id => title_name(id.parse()?)?,
    };
    Ok(format!(
        "Level {} | Experience {}\r\nAchievements {} | Appearances {}\r\nInventory {} | Depot {} | Stash {} | Inbox {}\r\nPage deaths {} | PvP kills {}\r\nTitles: {names}\r\nSelected: {selected}",
        v[0],
        v[1],
        v[2],
        v[3],
        v[4],
        v[5],
        v[6],
        v[7],
        value(e, "deaths")?,
        value(e, "kills")?
    ))
}

fn pend(panel: &mut Panel, intent: Intent) -> Result<FeatureCommand, Error> {
    let command = command(panel, intent)?;
    panel.pending = true;
    panel.pending_kind = command.kind;
    Ok(command)
}

fn captured_result(metadata: &str, payload: Vec<u8>) -> Result<GatedCommandResult, Error> {
    let fields: Vec<_> = metadata.split(',').collect();
    let [command_id, server_sequence, status] = fields.as_slice() else {
        return Err("invalid P12a result metadata".into());
    };
    let status = match *status {
        "Accepted" => CommandStatus::Accepted,
        "Rejected" => CommandStatus::Rejected,
        _ => return Err("unexpected P12a result status".into()),
    };
    Ok(GatedCommandResult {
        command_id: command_id.parse()?,
        status,
        server_sequence: server_sequence.parse()?,
        payload,
    })
}

// Feed the capture's negotiated IDs to the same panel initializer as desktop admission.
struct CapturedSelection(Vec<u32>);

impl crate::play::Stepper for CapturedSelection {
    fn feature_selected(&self, capability: u32) -> bool {
        self.0.contains(&capability)
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        unreachable!("selection adapter only serves admission initialization")
    }

    async fn serve(&mut self, _: std::time::Duration) -> Result<(), oteryn_session::SessionError> {
        unreachable!("selection adapter only serves admission initialization")
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        unreachable!("selection adapter only serves admission initialization")
    }

    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        unreachable!("selection adapter only serves admission initialization")
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        unreachable!("selection adapter only serves admission initialization")
    }
}

fn admit_panel(capabilities: &str) -> Result<Panel, Error> {
    let capabilities = capabilities
        .split(',')
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    let outbox = crate::play::Outbox(Default::default());
    outbox.properties_initialize(&CapturedSelection(capabilities));
    let panel = lock(&outbox.0).properties.character_info.clone();
    assert!(
        panel.selected,
        "desktop admission did not initialize character info"
    );
    assert!(
        panel.title_refusal_selected,
        "desktop admission did not initialize typed title refusal"
    );
    Ok(panel)
}

#[test]
fn e2e_p12a_replays_titles_and_refused_unearned_select() -> Result<(), Error> {
    let started = std::time::Instant::now();
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        if std::env::var_os("OTERYN_P12A_REPLAY_SESSION").is_some() {
            return Err("P12a replay capture directory is required".into());
        }
        return Ok(());
    };
    let captured = captured(std::path::Path::new(&path))?;
    let e = captured.expected.as_str();
    let session = value(e, "session")?;
    let expected_session = std::env::var("OTERYN_P12A_REPLAY_SESSION")?;
    assert!(!session.is_empty());
    assert_eq!(session, expected_session);
    let initial = captured_result(value(e, "initial_result")?, captured.initial)?;
    let selected = captured_result(value(e, "select_result")?, captured.select)?;
    let same = captured_result(value(e, "same_result")?, captured.same)?;
    let before = captured_result(value(e, "query_result")?, captured.query)?;
    let refused = captured_result(value(e, "refused_result")?, captured.refused)?;
    let after = captured_result(value(e, "after_result")?, captured.after)?;
    assert_eq!(before.status, CommandStatus::Accepted);
    assert_eq!(refused.status, CommandStatus::Rejected);
    assert_eq!(
        wire::decode_ineligible_title(&refused.payload).map(|title| title.id()),
        Some(value(e, "refused_title")?.parse()?)
    );
    assert_eq!(after.status, CommandStatus::Accepted);
    for (earlier, later) in [
        (&initial, &selected),
        (&selected, &before),
        (&before, &refused),
        (&refused, &same),
    ] {
        assert_eq!(earlier.command_id.checked_add(1), Some(later.command_id));
        assert!(earlier.server_sequence < later.server_sequence);
    }
    assert_ne!(value(e, "after_session")?, session);
    assert_eq!(after.command_id, 1);
    assert!(before.server_sequence < refused.server_sequence);
    assert!(after.server_sequence > 0);
    let mut panel = admit_panel(value(e, "capabilities")?)?;

    let owned = vec![
        wire::CharacterTitle::Cyclopscamper,
        wire::CharacterTitle::Trolltrasher,
    ];
    assert_eq!(value(e, "earned")?, "20,42");
    assert_eq!(value(e, "selected")?, "42");
    assert_eq!(value(e, "refused_title")?, "4");
    let query = pend(&mut panel, Intent::Query)?;
    apply(&mut panel, &query, &initial);
    assert_eq!(panel.feedback, "Character information updated");
    assert_eq!(
        panel.own_titles,
        Some(OwnTitles {
            earned: owned.clone(),
            selected: None
        })
    );
    let (commands, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let link = PlayLink {
        owns_session: false,
        commands,
        mailbox: Default::default(),
    };
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Character titles — Ctrl+Alt+Shift+Y")
        .ok_or("registered Character titles form missing")?;
    panel.titles_open = true;
    lock(&link.mailbox).properties.character_info = panel;
    let picker = link.feature_form_view(form);
    let row = picker
        .text
        .lines()
        .find_map(|line| line.strip_suffix(". Trolltrasher — Earned"))
        .ok_or("Trolltrasher is missing from the visible picker")?;
    let action = picker
        .buttons
        .iter()
        .position(|button| *button == "Use selected")
        .ok_or("Use selected button missing")?;
    let mut fields = picker.fields;
    fields[2] = row.to_owned();
    link.feature_form_submit(form, action, fields);
    let PlayCommand::Feature(select) = receiver.try_recv()? else {
        return Err("Use selected submitted a non-feature command".into());
    };
    assert!(
        receiver.try_recv().is_err(),
        "Use selected submitted more than one command"
    );
    let mut panel = link.character_info_panel();
    assert!(panel.pending);
    assert_eq!(select.capability, wire::CAPABILITY_CHARACTER_INFO_V1);
    assert_eq!(select.kind, wire::COMMAND_TYPE_CHARACTER_INFO);
    assert_eq!(select.payload, [3, 42]);
    apply(&mut panel, &select, &selected);
    assert_eq!(panel.feedback, "Character information updated");
    assert_eq!(
        panel.own_titles,
        Some(OwnTitles {
            earned: owned.clone(),
            selected: Some(wire::CharacterTitle::Trolltrasher),
        })
    );
    let query = pend(&mut panel, Intent::Query)?;
    assert_eq!(query.payload, [0, 0, 0, 50]);
    apply(&mut panel, &query, &before);
    assert_eq!(panel.feedback, "Character information updated");
    let confirmed = visible(e)?;
    assert_eq!(panel.summary, confirmed);

    let own = OwnTitles {
        earned: value(e, "earned")?
            .split(',')
            .map(|id| {
                wire::CharacterTitle::from_id(id.parse()?)
                    .ok_or_else(|| "unknown earned title".into())
            })
            .collect::<Result<Vec<_>, Error>>()?,
        selected: Some(
            wire::CharacterTitle::from_id(value(e, "selected")?.parse()?)
                .ok_or("unknown selected title")?,
        ),
    };
    assert_eq!(panel.own_titles, Some(own.clone()));
    panel.title_filter = TitleFilter::Earned;
    let picker = title_rows(&panel);
    assert_eq!(picker.len(), own.earned.len());
    assert!(
        picker
            .iter()
            .all(|row| row.earned && own.earned.contains(&row.title))
    );
    assert_eq!(
        picker
            .iter()
            .filter(|row| row.selected)
            .map(|row| row.title)
            .collect::<Vec<_>>(),
        own.selected.into_iter().collect::<Vec<_>>()
    );

    let mut locked_panel = panel.clone();
    locked_panel.title_filter = TitleFilter::Locked;
    lock(&link.mailbox).properties.character_info = locked_panel;
    let picker = link.feature_form_view(form);
    let row = picker
        .text
        .lines()
        .find_map(|line| line.strip_suffix(". Reigning Drome Champion — Locked"))
        .ok_or("Reigning Drome Champion is missing from the locked picker")?;
    let mut fields = picker.fields;
    fields[2] = row.to_owned();
    link.feature_form_submit(form, action, fields);
    assert_eq!(
        receiver.try_recv().err(),
        Some(tokio::sync::mpsc::error::TryRecvError::Empty),
        "Use selected enqueued a command for a locked title"
    );
    let blocked = link.character_info_panel();
    assert_eq!(blocked.feedback, "Locked or ineligible");
    assert!(!blocked.pending);
    assert_eq!(blocked.summary, confirmed);
    assert_eq!(blocked.own_titles, Some(own.clone()));

    // A raw Select separately exercises server enforcement.
    panel.fields[3] = value(e, "refused_title")?.to_owned();
    let select = pend(&mut panel, Intent::Select)?;
    assert_eq!(select.payload, [3, value(e, "refused_title")?.parse()?]);
    apply(&mut panel, &select, &refused);
    assert_eq!(panel.feedback, "Locked or ineligible");
    assert_eq!(panel.summary, confirmed);
    assert!(!panel.pending);
    assert_eq!(panel.own_titles, Some(own.clone()));

    let query = pend(&mut panel, Intent::Query)?;
    apply(&mut panel, &query, &same);
    assert_eq!(panel.feedback, "Character information updated");
    assert_eq!(panel.own_titles, Some(own.clone()));
    assert_eq!(panel.summary, confirmed);

    // A new panel must build both the summary and picker from the new session's reply.
    panel = admit_panel(value(e, "after_capabilities")?)?;
    let query = pend(&mut panel, Intent::Query)?;
    apply(&mut panel, &query, &after);
    assert_eq!(panel.feedback, "Character information updated");
    assert!(!panel.pending);
    assert_eq!(panel.summary, confirmed);
    assert_eq!(panel.own_titles, Some(own));
    panel.titles_open = true;
    lock(&link.mailbox).properties.character_info = panel.clone();
    let picker = link.feature_form_view(form);
    assert_eq!(picker.fields, ["", "1", ""]);
    let mut expected = String::from("Trolltrasher\nCharacter information updated");
    let mut titles = wire::CharacterTitle::ALL;
    titles.sort_by_key(|title| title.name());
    for (index, title) in titles.into_iter().enumerate() {
        let state = match title {
            wire::CharacterTitle::Trolltrasher => "Earned — Selected",
            wire::CharacterTitle::Cyclopscamper => "Earned",
            _ => "Locked",
        };
        expected.push_str(&format!("\n{}. {} — {state}", index + 1, title.name()));
    }
    assert_eq!(picker.text, expected, "default title picker after relog");

    // Negative control: append a trailing byte to the captured valid reply.
    let mut trailing = before;
    trailing.payload.push(0);
    let confirmed_titles = panel.own_titles.clone();
    let query = pend(&mut panel, Intent::Query)?;
    apply(&mut panel, &query, &trailing);
    assert_eq!(panel.feedback, "Invalid character information reply");
    assert!(!panel.pending);
    assert_eq!(panel.summary, confirmed);
    assert_eq!(panel.own_titles, confirmed_titles);

    println!(
        "SEAM_EVIDENCE e2e_all scenario=P12a.client status=PASS seconds={:.3} session={session}",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
