//! N01 replay: a captured house-owner guest-list update and its stale refusal, applied through the
//! production apps/client house path (`house_request` -> `prepare` -> `properties_result` ->
//! client-ui `Panel::apply`). The server-side decoder checks the request the client builds.
use crate::combat_input::PlayCommand;
use crate::play::{mailbox::lock, play_channel};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_protocol_oteryn::house as wire;

const TOWN: &str = "oteryn:content.area.city.thais";

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

fn bytes(value: &serde_json::Value) -> TestResult<Vec<u8>> {
    let text = value.as_str().ok_or("missing capture bytes")?;
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("invalid capture hex".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| Ok(u8::from_str_radix(&text[at..at + 2], 16)?))
        .collect()
}

fn text(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn number(value: &serde_json::Value) -> TestResult<u64> {
    value
        .as_u64()
        .ok_or_else(|| "missing capture number".into())
}

fn reply(value: &serde_json::Value, previous: &mut (u64, u64)) -> TestResult<GatedCommandResult> {
    let command_id = number(&value["command_id"])?;
    let server_sequence = number(&value["server_sequence"])?;
    let payload = bytes(&value["payload"])?;
    if command_id <= previous.0
        || server_sequence <= previous.1
        || payload.is_empty()
        || number(&value["status"])? != CommandStatus::Accepted as u64
    {
        return Err("invalid N01 reply sequence, status or payload".into());
    }
    *previous = (command_id, server_sequence);
    Ok(GatedCommandResult {
        command_id,
        server_sequence,
        status: CommandStatus::Accepted,
        payload,
    })
}

#[test]
#[ignore = "requires a fresh node-boot N01 capture"]
fn e2e_n01_house_owner_guest_update_and_stale_refusal() -> TestResult<()> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let capture: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::path::Path::new(&root).join("n01-capture.json"),
    )?)?;
    let session: [u8; 16] = bytes(&capture["session"])?
        .try_into()
        .map_err(|_| "invalid session")?;
    assert_eq!(text(&session), std::env::var("N01_CAPTURE_SESSION")?);
    let world: [u8; 16] = bytes(&capture["world"])?
        .try_into()
        .map_err(|_| "invalid world")?;
    let member: [u8; 16] = bytes(&capture["member"])?
        .try_into()
        .map_err(|_| "invalid guest")?;
    let house = capture["house"].as_str().ok_or("missing house identity")?;
    let revision = number(&capture["page_acl_revision"])?;
    let new_revision = number(&capture["acl_revision"])?;
    let pages = capture["pages"]
        .as_array()
        .ok_or("missing catalogue pages")?;
    assert!((1..=6).contains(&pages.len()));
    let request = bytes(&capture["request"])?;
    // Two independently driven client views of the same pre-edit catalogue.
    // The second never observes the first edit, so it issues the exact stale request.
    for stale in [false, true] {
        let mut previous = (0, 0);
        let (link, mut receiver, outbox) = play_channel();
        lock(&link.mailbox).properties.house.initialize(true);
        link.house_world(&text(&world));
        link.house_edit(1, TOWN.into());
        for (index, frame) in pages.iter().enumerate() {
            link.house_request(usize::from(index != 0));
            let PlayCommand::Feature(query) = receiver.try_recv()? else {
                return Err("catalogue query was not enqueued".into());
            };
            assert_eq!((query.capability, query.kind), (49, 57));
            assert_eq!(query.payload, bytes(&frame["request"])?);
            let result = reply(&frame["reply"], &mut previous)?;
            outbox.properties_result(&query, &result);
        }
        let accepted = reply(&capture["acl"], &mut previous)?;
        let conflict = reply(&capture["stale"], &mut previous)?;
        assert_eq!(
            oteryn_client_runtime::house::result(&accepted.payload)?,
            (wire::HouseDisposition::Ok as u64, new_revision)
        );
        assert_eq!(
            oteryn_client_runtime::house::result(&conflict.payload)?,
            (wire::HouseDisposition::Conflict as u64, 0)
        );
        let panel = link.house_panel();
        let position = panel
            .model
            .page
            .rows
            .iter()
            .position(|row| row.house == house)
            .ok_or("captured house is not in the client page")?;
        let row = &panel.model.page.rows[position];
        assert!(row.owned);
        assert_eq!(row.acl_revision, revision);
        assert_eq!(panel.model.feedback, "House updated");

        link.house_edit(2, (position + 1).to_string());
        link.house_edit(4, text(&member));
        link.house_edit(6, "CONFIRM".into());
        link.house_request(3);
        let PlayCommand::Feature(command) = receiver.try_recv()? else {
            return Err("guest update was not enqueued".into());
        };
        assert_eq!((command.capability, command.kind), (49, 56));
        assert_eq!(command.payload, request);
        assert_eq!(
            wire::decode_house_intent(&command.payload).map_err(|error| format!("{error:?}"))?,
            wire::HouseIntent {
                world,
                house: house.to_owned(),
                action: wire::HouseAction::Acl {
                    subowners: false,
                    revision,
                    members: vec![member],
                },
            }
        );
        let (result, feedback, expected_revision) = if stale {
            (
                &conflict,
                "The server refused the action: catalogue changed; refresh before retrying",
                revision,
            )
        } else {
            (&accepted, "House updated", new_revision)
        };
        outbox.properties_result(&command, result);
        let panel = link.house_panel();
        assert!(panel.model.pending.is_none());
        assert_eq!(panel.model.feedback, feedback);
        let rendered = oteryn_client_ui::house::panel_text(&panel.model);
        assert_eq!(rendered.lines().nth(1), Some(feedback));
        let expected_row = format!("{}. {house} [house; owned by you]", position + 1);
        assert_eq!(
            rendered
                .lines()
                .filter(|line| *line == expected_row)
                .count(),
            1
        );
        assert_eq!(
            panel.model.page.rows[position].acl_revision,
            expected_revision
        );
        assert!(receiver.try_recv().is_err());
    }
    Ok(())
}
