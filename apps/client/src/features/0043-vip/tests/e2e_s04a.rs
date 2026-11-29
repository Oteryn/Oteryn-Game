//! S04a replay through the native VIP command, refresh and sidebar paths.
use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::Stepper;
#[cfg(bevy_shell)]
use crate::play::feature_0043_vip::protocol::send_vip;
use crate::vip_sidebar_model::Snapshot;
use oteryn_client_runtime::vip::CommandStatus;
#[cfg(bevy_shell)]
use oteryn_client_ui::vip::panel_text;
use oteryn_client_ui::vip::{Intent, VipCommand, VipPanel, VipResponse, request, vip};
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::time::Duration;

type Error = Box<dyn std::error::Error>;

#[cfg(bevy_shell)]
struct Replay {
    initial: Vec<u8>,
    added: Vec<u8>,
    listed: Vec<u8>,
    duplicate: Vec<u8>,
    expected: String,
    refresh: [Vec<u8>; 6],
}

fn payload_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn value<'a>(text: &'a str, key: &str) -> Result<&'a str, Error> {
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected line {key} absent").into())
}

fn verify_payload(expected: &str, label: &str, bytes: &[u8]) -> Result<(), Error> {
    let digest = payload_digest(bytes);
    if value(expected, &format!("{label}_sha256"))? != digest {
        return Err(format!("S04a {label} payload does not match its live manifest").into());
    }
    Ok(())
}

#[cfg(bevy_shell)]
fn load() -> Result<Replay, Error> {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let root = std::path::Path::new(&root);
        let expected = std::fs::read_to_string(root.join("s04a-expected.txt"))?;
        if std::env::var("OTERYN_S04A_LIVE_MANIFEST")? != expected.replace('\n', ";") {
            return Err("S04a manifest does not match the live capture evidence".into());
        }
        let session = value(&expected, "session")?;
        let mut prior: Option<(u64, u64)> = None;
        let mut read = |label: &str| -> Result<Vec<u8>, Error> {
            let bytes = std::fs::read(root.join(format!("s04a-{label}.bin")))?;
            verify_payload(&expected, label, &bytes)?;
            let line_end = bytes
                .iter()
                .position(|byte| *byte == b'\n')
                .ok_or("VIP capture missing its wire binding")?;
            let (binding, payload) = (&bytes[..line_end], &bytes[line_end + 1..]);
            let fields: Vec<_> = std::str::from_utf8(binding)?.split(' ').collect();
            let [captured_session, command, sequence] = fields.as_slice() else {
                return Err("invalid VIP capture wire binding".into());
            };
            let command: u64 = command.parse()?;
            let sequence: u64 = sequence.parse()?;
            if *captured_session != session
                || command == 0
                || sequence == 0
                || prior.is_some_and(|(previous_command, previous_sequence)| {
                    previous_command.checked_add(1) != Some(command)
                        || previous_sequence >= sequence
                })
            {
                return Err(
                    "VIP capture does not belong to the expected session or command chain".into(),
                );
            }
            prior = Some((command, sequence));
            Ok(payload.to_vec())
        };
        let initial = read("initial")?;
        let added = read("added")?;
        let refresh = [
            read("after-add")?,
            read("group")?,
            read("after-group")?,
            read("edited")?,
            read("after-edit")?,
            read("renamed")?,
        ];
        let listed = read("listed")?;
        let duplicate = read("duplicate")?;
        return Ok(Replay {
            initial,
            added,
            listed,
            duplicate,
            expected,
            refresh,
        });
    }
    Err("missing live S04a capture directory".into())
}

fn response(bytes: &[u8]) -> Result<VipResponse, Error> {
    Ok(VipResponse {
        status: CommandStatus::Accepted,
        result: vip::decode_result(bytes).map_err(|e| format!("{e:?}"))?,
    })
}

fn only_item<'a>(view: &'a serde_json::Value, field: &str) -> Result<&'a serde_json::Value, Error> {
    match view[field].as_array().map(Vec::as_slice) {
        Some([item]) => Ok(item),
        _ => Err(format!("S04a replay requires exactly one item in {field}").into()),
    }
}

fn check_first_page_query(command: &VipCommand) -> Result<(), Error> {
    let decoded = vip::decode_request(command.kind, &command.payload)
        .map_err(|error| format!("VIP Query decode: {error:?}"))?;
    if decoded.operation != vip::Operation::Query || decoded.number != 0 {
        return Err("S04a replay requires a VIP Query with cursor 0".into());
    }
    Ok(())
}

fn check_group_encoder(intent: Intent, expected: vip::Request) -> Result<(), Error> {
    let mut panel = VipPanel {
        selected: true,
        ..VipPanel::default()
    };
    let command = request(&mut panel, intent).ok_or("VIP intent did not encode")?;
    let (kind, bytes) = vip::encode_request(&expected).map_err(|error| format!("{error:?}"))?;
    if (command.kind, command.payload.as_slice()) != (kind, bytes.as_slice()) {
        return Err(format!("VIP encoder mismatch for {:?}", expected.operation).into());
    }
    Ok(())
}

struct CapturePeer {
    exchanges: VecDeque<(VipCommand, VipResponse)>,
}

impl Stepper for CapturePeer {
    async fn vip(&mut self, command: &VipCommand) -> Result<VipResponse, SessionError> {
        let (expected, response) = self
            .exchanges
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        if command.kind != expected.kind || command.payload != expected.payload {
            return Err(SessionError::SessionUnusable);
        }
        Ok(response)
    }
    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        Err(SessionError::SessionUnusable)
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
        Err(SessionError::SessionUnusable)
    }
}

fn wire_command(operation: vip::Operation, number: u64, text: &str) -> Result<VipCommand, Error> {
    VipCommand::new(&vip::Request {
        operation,
        number,
        text: text.into(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .ok_or_else(|| "expected VIP request did not encode".into())
}

fn checked_sidebar(panel: &VipPanel) -> Result<Snapshot, Error> {
    let snapshot = Snapshot::read(panel)?;
    let raw: serde_json::Value =
        serde_json::from_str(panel.view.as_deref().ok_or("VIP view absent")?)?;
    if snapshot.shown != Some(true)
        || !snapshot.consents.is_empty()
        || raw["consents"].as_array().is_none()
        || snapshot
            .groups
            .iter()
            .any(|group| !(4..=8).contains(&group.group))
        || snapshot.next_entry != Some(0)
    {
        return Err("unexpected S04a sidebar visibility, consents, or cursor".into());
    }
    Ok(snapshot)
}

fn check_refresh_view(panel: &VipPanel, expected: &VipResponse) -> Result<(), Error> {
    if panel.revision != expected.result.revision
        || panel.view.as_deref() != Some(expected.result.view.as_str())
    {
        return Err("native VIP mutation did not publish its captured refresh".into());
    }
    Ok(())
}

fn check_catalog(
    catalog: &[crate::vip_sidebar_model::Group],
    custom: Option<(u8, &str)>,
) -> Result<(), Error> {
    // https://tibia.fandom.com/wiki/VIP#VIP_Groups
    let expected = [(1, "Enemies"), (2, "Friends"), (3, "Trading Partners")]
        .into_iter()
        .chain(custom);
    if !catalog
        .iter()
        .map(|group| (group.group, group.name.as_str()))
        .eq(expected)
    {
        return Err(
            "native VIP catalog differs from the exact predefined and custom groups".into(),
        );
    }
    Ok(())
}

#[cfg(bevy_shell)]
async fn replay_native_refresh(
    replay: &Replay,
    refresh: &[Vec<u8>; 6],
    name: &str,
    entry: u64,
    group: u8,
) -> Result<(), Error> {
    use vip::Operation;
    let [
        after_add,
        group_added,
        after_group,
        edited,
        after_edit,
        renamed,
    ] = refresh;
    let edit = VipCommand::new(&vip::Request {
        operation: Operation::Edit,
        number: entry,
        text: "node-boot friend".into(),
        icon: 7,
        notify: true,
        groups: vec![group],
    })
    .ok_or("expected Edit did not encode")?;
    let page = || wire_command(Operation::Query, 0, "");
    let mut peer = CapturePeer {
        exchanges: VecDeque::from([
            (page()?, response(&replay.initial)?),
            (
                wire_command(Operation::Add, 0, name)?,
                response(&replay.added)?,
            ),
            (page()?, response(after_add)?),
            (
                wire_command(Operation::GroupAdd, 0, "Raid Friends")?,
                response(group_added)?,
            ),
            (page()?, response(after_group)?),
            (edit, response(edited)?),
            (page()?, response(after_edit)?),
            (
                wire_command(Operation::GroupRename, u64::from(group), "Raid Team")?,
                response(renamed)?,
            ),
            (page()?, response(&replay.listed)?),
            (
                wire_command(Operation::Add, 0, name)?,
                response(&replay.duplicate)?,
            ),
        ]),
    };
    let mut ui = crate::bevy_shell::S04aReplayUi::new()?;
    ui.outbox.vip_initialize(true);
    let command = ui.open()?;
    send_vip(&mut peer, &ui.outbox, &command).await?;
    let initial = checked_sidebar(&ui.panel()?)?;
    assert!(initial.entries.is_empty() && initial.groups.is_empty());
    let readbacks = [after_add, after_group, after_edit, &replay.listed];
    for receipt in [group_added, renamed] {
        let result = response(receipt)?.result;
        assert_eq!((result.code, result.number), (1, u64::from(group)));
    }
    for (index, ((intent, readback), custom)) in [
        Intent::Add(name.into()),
        Intent::GroupAdd("Raid Friends".into()),
        Intent::Edit {
            number: entry,
            text: "node-boot friend".into(),
            icon: 7,
            notify: true,
            groups: vec![group],
        },
        Intent::GroupRename(u64::from(group), "Raid Team".into()),
    ]
    .into_iter()
    .zip(readbacks)
    .zip([
        None,
        Some("Raid Friends"),
        Some("Raid Friends"),
        Some("Raid Team"),
    ])
    .enumerate()
    {
        let command = ui.submit(intent)?;
        send_vip(&mut peer, &ui.outbox, &command).await?;
        let panel = ui.panel()?;
        check_refresh_view(&panel, &response(readback)?)?;
        let snapshot = checked_sidebar(&panel)?;
        check_catalog(&snapshot.group_catalog(), custom.map(|name| (group, name)))?;
        let [contact] = snapshot.entries.as_slice() else {
            return Err("native VIP sidebar requires exactly one contact".into());
        };
        let edited = index >= 2;
        assert_eq!((contact.entry, contact.name.as_str()), (entry, name));
        assert_eq!(
            contact.description.as_deref(),
            Some(if edited { "node-boot friend" } else { "" })
        );
        assert_eq!(contact.icon, Some(if edited { 7 } else { 0 }));
        assert_eq!(contact.notify, Some(edited));
        let groups: &[u8] = if edited {
            std::slice::from_ref(&group)
        } else {
            &[]
        };
        assert_eq!(contact.groups.as_deref(), Some(groups));
        ui.assert_rendered(entry, name, if edited { 7 } else { 0 }, "")?;
        assert!(!panel.pending);
        assert!(panel.feedback.is_none());
    }
    let before = ui.panel()?;
    let command = ui.submit(Intent::Add(name.into()))?;
    send_vip(&mut peer, &ui.outbox, &command).await?;
    let refused = ui.panel()?;
    ui.assert_rendered(entry, name, 7, "Character is already listed")?;
    assert_eq!(
        refused.feedback.as_deref(),
        Some("Character is already listed")
    );
    assert_eq!(refused.view, before.view);
    assert_eq!(Some(refused.revision), before.revision.checked_add(1));
    assert_eq!(
        panel_text(&refused),
        format!(
            "{}\r\nCharacter is already listed",
            before.view.ok_or("VIP view absent")?
        )
    );
    assert!(
        peer.exchanges.is_empty(),
        "VIP refresh did not consume the captured exchanges"
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
#[ignore = "requires the live node-boot capture and manifest"]
fn vip_replay_add_edit_query_and_duplicate_refusal() -> Result<(), Error> {
    let replay = load()?;
    let name = value(&replay.expected, "name")?;
    let entry: u64 = value(&replay.expected, "entry")?.parse()?;
    let group: u64 = value(&replay.expected, "group")?.parse()?;
    let group = u8::try_from(group)?;
    assert!((4..=8).contains(&group), "invalid custom VIP group");
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(replay_native_refresh(
        &replay,
        &replay.refresh,
        name,
        entry,
        group,
    ))?
}

#[test]
fn rejects_extra_rows_and_equivalent_payload_substitution() -> Result<(), Error> {
    let view = serde_json::json!({"entries": [1, 2], "groups": [1, 2]});
    assert!(only_item(&view, "entries").is_err());
    assert!(only_item(&view, "groups").is_err());
    let encode = |view| vip::encode_result(1, 8, 0, 0, view).map_err(|error| format!("{error:?}"));
    let original = encode("{}")?;
    let substitute = encode("{ }")?;
    let expected = format!("listed_sha256={}", payload_digest(&original));
    verify_payload(&expected, "listed", &original)?;
    assert!(verify_payload(&expected, "listed", &substitute).is_err());
    Ok(())
}

#[test]
fn rejects_wrong_edit_and_group_intents() {
    for (intent, operation, number, text, icon, notify, groups) in [
        (
            Intent::GroupAdd("Wrong".into()),
            vip::Operation::GroupAdd,
            0,
            "Raid Friends",
            0,
            false,
            vec![],
        ),
        (
            Intent::GroupRename(8, "Raid Team".into()),
            vip::Operation::GroupRename,
            4,
            "Raid Team",
            0,
            false,
            vec![],
        ),
        (
            Intent::Edit {
                number: 1,
                text: "node-boot friend".into(),
                icon: 7,
                notify: false,
                groups: vec![4],
            },
            vip::Operation::Edit,
            1,
            "node-boot friend",
            7,
            true,
            vec![4],
        ),
    ] {
        assert!(
            check_group_encoder(
                intent,
                vip::Request {
                    operation,
                    number,
                    text: text.into(),
                    icon,
                    notify,
                    groups,
                }
            )
            .is_err()
        );
    }
}

#[test]
fn rejects_add_revision_as_query_cursor() -> Result<(), Error> {
    let mut panel = VipPanel {
        selected: true,
        revision: 1,
        ..VipPanel::default()
    };
    let revision = panel.revision;
    let wrong =
        request(&mut panel, Intent::Query(revision)).ok_or("nonzero Query did not encode")?;
    assert!(check_first_page_query(&wrong).is_err());
    panel.pending = false;
    let first_page =
        request(&mut panel, Intent::Query(0)).ok_or("first-page Query did not encode")?;
    check_first_page_query(&first_page)
}

#[test]
fn native_sidebar_rejects_malformed_visibility_and_consents() {
    for (field, value) in [
        ("shown", serde_json::json!("true")),
        ("consents", serde_json::json!({})),
    ] {
        let mut view = serde_json::json!({"entries": [], "groups": [], "next_entry": 0, "shown": true, "consents": []});
        view[field] = value;
        let panel = VipPanel {
            view: Some(view.to_string()),
            ..VipPanel::default()
        };
        assert!(checked_sidebar(&panel).is_err());
    }
}

#[test]
fn native_sidebar_rejects_group_ids_outside_the_custom_catalog() {
    for id in [0, 1, 2, 3, 9, 255] {
        let view = serde_json::json!({
            "entries": [],
            "groups": [{"group": id, "name": "Invalid custom group"}],
            "next_entry": 0,
            "shown": true,
            "consents": [],
        });
        let panel = VipPanel {
            view: Some(view.to_string()),
            ..VipPanel::default()
        };
        assert!(
            checked_sidebar(&panel).is_err(),
            "accepted custom group {id}"
        );
    }
}

#[tokio::test]
async fn native_refresh_transport_rejects_wrong_cursor() -> Result<(), Box<dyn std::error::Error>> {
    let payload = vip::encode_result(1, 1, 0, 0, "").map_err(|err| format!("{err:?}"))?;
    let mut peer = CapturePeer {
        exchanges: VecDeque::from([(
            wire_command(vip::Operation::Query, 0, "")?,
            response(&payload)?,
        )]),
    };
    assert!(
        peer.vip(&wire_command(vip::Operation::Query, 1, "")?)
            .await
            .is_err()
    );
    Ok(())
}

#[test]
fn native_replay_rejects_missing_refresh_and_predefined_group() -> Result<(), Error> {
    let page = r#"{"entries":[],"groups":[],"next_entry":0,"shown":true,"consents":[]}"#;
    let payload = vip::encode_result(1, 1, 0, 0, page).map_err(|err| format!("{err:?}"))?;
    let expected = response(&payload)?;
    let mut panel = VipPanel {
        revision: 1,
        ..VipPanel::default()
    };
    assert!(check_refresh_view(&panel, &expected).is_err());
    panel.view = Some(page.into());
    check_refresh_view(&panel, &expected)?;
    let mut catalog = checked_sidebar(&panel)?.group_catalog();
    check_catalog(&catalog, None)?;
    catalog.remove(1);
    assert!(check_catalog(&catalog, None).is_err());
    Ok(())
}
