//! W12 replay: the Cyclopedia map QUERY, FIND and START replies applied by the production
//! client reducer `apply` (`protocol.rs`); requests are built by the production `command`.
use super::*;
use oteryn_client_runtime::raw_feature::CommandStatus;

type Error = Box<dyn std::error::Error>;

struct Replies {
    query: GatedCommandResult,
    atlas_open: GatedCommandResult,
    progress: GatedCommandResult,
    complete: GatedCommandResult,
    find: GatedCommandResult,
    start: GatedCommandResult,
    refused: GatedCommandResult,
    relog_atlas: GatedCommandResult,
    relog: GatedCommandResult,
    relog_speed: GatedCommandResult,
    earned_atlas: GatedCommandResult,
    earned_map: GatedCommandResult,
    earned_speed: GatedCommandResult,
    earned_relog_speed: GatedCommandResult,
    notice: Vec<u8>,
    expected: String,
}

fn replies() -> Result<Replies, Error> {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let root = std::path::Path::new(&root).join("w12");
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        let mut frame = |name| -> Result<Vec<u8>, Error> {
            let bytes = std::fs::read(root.join(name))?;
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(&bytes);
            Ok(bytes)
        };
        let mut read = |name| -> Result<GatedCommandResult, Error> {
            let frame = frame(name)?;
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
            envelope.validate(oteryn_protocol_oteryn::Direction::ServerToClient, true)?;
            assert_eq!(
                envelope.message_type(),
                oteryn_protocol_oteryn::MessageType::CommandResult
            );
            let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
            Ok(GatedCommandResult {
                command_id: result.command_id,
                server_sequence: envelope.server_sequence(),
                status: result.status,
                payload: result.payload.to_vec(),
            })
        };
        let replies = Replies {
            query: read("w12-query.bin")?,
            atlas_open: read("w12-atlas-open.bin")?,
            progress: read("w12-progress.bin")?,
            complete: read("w12-complete.bin")?,
            relog_atlas: read("w12-relog-atlas.bin")?,
            relog: read("w12-relog.bin")?,
            relog_speed: read("w12-relog-speed.bin")?,
            earned_atlas: read("w12-earned-atlas.bin")?,
            earned_map: read("w12-earned-map.bin")?,
            earned_speed: read("w12-earned-speed.bin")?,
            earned_relog_speed: read("w12-earned-relog-speed.bin")?,
            find: read("w12-find.bin")?,
            start: read("w12-start.bin")?,
            refused: read("w12-refused.bin")?,
            notice: frame("w12-notice.bin")?,
            expected: std::fs::read_to_string(root.join("w12-expected.txt"))?,
        };
        let binding = value(&replies.expected, "binding")?;
        assert_eq!(std::env::var("W12_CAPTURE_BINDING")?, binding);
        let (_, description) = replies
            .expected
            .split_once('\n')
            .ok_or("missing W12 capture description")?;
        digest.update(description.as_bytes());
        let proof: String = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let proof = format!("sha256={proof}");
        assert!(
            binding.split_whitespace().any(|token| token == proof),
            "W12 capture digest mismatch"
        );
        let sessions = [
            "session",
            "relog_session",
            "earned_session",
            "earned_relog_session",
        ]
        .into_iter()
        .map(|field| {
            binding
                .split_whitespace()
                .find_map(|token| token.split_once('=').filter(|(name, _)| *name == field))
                .map(|(_, id)| id)
                .filter(|id| id.len() == 36)
                .ok_or("W12 capture binding missing a session ID")
        })
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
        assert_eq!(sessions.len(), 4);
        for (field, sequence) in [
            ("sequence", replies.refused.server_sequence),
            ("relog_sequence", replies.relog.server_sequence),
            ("relog_speed_sequence", replies.relog_speed.server_sequence),
            (
                "earned_speed_sequence",
                replies.earned_speed.server_sequence,
            ),
            (
                "earned_relog_speed_sequence",
                replies.earned_relog_speed.server_sequence,
            ),
        ] {
            assert!(
                binding
                    .split_whitespace()
                    .any(|token| token == format!("{field}={sequence}"))
            );
        }
        for (before, after) in [
            (&replies.query, &replies.atlas_open),
            (&replies.atlas_open, &replies.progress),
            (&replies.progress, &replies.complete),
            (&replies.complete, &replies.find),
            (&replies.find, &replies.start),
            (&replies.start, &replies.refused),
        ] {
            assert!(after.command_id > before.command_id);
            assert!(after.server_sequence > before.server_sequence);
        }
        for (atlas, map) in [
            (&replies.relog_atlas, &replies.relog),
            (&replies.earned_atlas, &replies.earned_map),
        ] {
            assert_eq!(atlas.status, CommandStatus::Accepted);
            assert_eq!(map.command_id, atlas.command_id + 1);
            assert!(map.server_sequence > atlas.server_sequence);
        }
        assert_eq!(replies.relog_speed.command_id, replies.relog.command_id + 1);
        assert!(replies.relog_speed.server_sequence > replies.relog.server_sequence);
        assert_eq!(
            replies.earned_speed.command_id,
            replies.earned_map.command_id + 1
        );
        assert!(replies.earned_speed.server_sequence > replies.earned_map.server_sequence);
        let earned = decode(&replies.earned_map)?;
        assert_eq!(
            (
                earned.code,
                earned.found,
                earned.area_percent,
                earned.discovered
            ),
            (0, 7, 100, true)
        );
        assert_eq!(replies.earned_speed.status, CommandStatus::Accepted);
        assert_eq!(replies.earned_speed.payload, 100u16.to_le_bytes());
        let restored = &replies.earned_relog_speed;
        assert_eq!(restored.status, CommandStatus::Accepted);
        assert_eq!(restored.payload, 100u16.to_le_bytes());
        return Ok(replies);
    }
    Err("W12 live capture directory is required".into())
}

fn control_replies() -> Result<Replies, Error> {
    let mut expected = String::new();
    let mut encode = |prefix, code, revision, found, discovered, percent| -> Result<_, Error> {
        expected.push_str(&format!(
            "{prefix}_code={code}\n{prefix}_revision={revision}\n{prefix}_discovered={discovered}\n{prefix}_found={found}\n{prefix}_percent={percent}\n{prefix}_pool=12\n{prefix}_epoch=3\n{prefix}_improved=false\n{prefix}_visible=[]\n"
        ));
        let payload = wire::encode_wire_result(&wire::MapResult {
            code,
            revision,
            discovered,
            found,
            area_percent: percent,
            pool: 12,
            epoch: 3,
            improved: false,
            visible: vec![],
        })
        .map_err(|error| format!("{error:?}"))?;
        Ok(result(CommandStatus::Accepted, &payload))
    };
    Ok(Replies {
        query: encode("query", 0, 4, 0, false, 0)?,
        atlas_open: result(CommandStatus::Rejected, &[]),
        progress: encode("progress", 0, 10, 6, false, 0)?,
        complete: encode("complete", 0, 11, 7, true, 25)?,
        find: encode("find", 0, 11, 7, true, 25)?,
        start: encode("start", 3, 11, 7, true, 25)?,
        refused: result(CommandStatus::Rejected, &[]),
        relog_atlas: result(CommandStatus::Rejected, &[]),
        relog: encode("relog", 0, 12, 7, true, 25)?,
        relog_speed: result(CommandStatus::Accepted, &[0, 0]),
        earned_atlas: result(CommandStatus::Rejected, &[]),
        earned_map: encode("earned", 0, 11, 7, true, 100)?,
        earned_speed: result(CommandStatus::Accepted, &100u16.to_le_bytes()),
        earned_relog_speed: result(CommandStatus::Accepted, &100u16.to_le_bytes()),
        notice: Vec::new(),
        expected,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected line {key} absent").into())
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload: payload.to_vec(),
    }
}

fn pending(kind: u32) -> Panel {
    Panel {
        selected: true,
        open: true,
        pending: true,
        pending_kind: kind,
        ..Panel::default()
    }
}

fn summary(expected: &str, prefix: &str) -> Result<String, Error> {
    let field = |name: &str| value(expected, &format!("{prefix}_{name}"));
    Ok(format!(
        "Current exploration area | Revision {} | Discovered: {}\r\nFound {}/7 | Area {}% | Pool {} | Epoch {} | Improved: {}\r\nVisible points: {}",
        field("revision")?,
        field("discovered")?,
        field("found")?,
        field("percent")?,
        field("pool")?,
        field("epoch")?,
        field("improved")?,
        field("visible")?,
    ))
}

#[test]
#[ignore = "node boot supplies fresh W12 captures"]
fn e2e_w12_replays_map_query_find_and_start() -> Result<(), Error> {
    let replies = replies()?;
    if !cfg!(bevy_shell) {
        return Err("W12 replay requires the native Bevy shell".into());
    }
    let expected = replies.expected.as_str();
    use oteryn_protocol_oteryn::{Direction, MessageType, tutorial_notices};
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&replies.notice)?;
    envelope.validate(Direction::ServerToClient, true)?;
    assert_eq!(envelope.message_type(), MessageType::StateDelta);
    let sequence = envelope.server_sequence();
    assert!(
        sequence > replies.progress.server_sequence && sequence <= replies.complete.server_sequence
    );
    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
    assert_eq!(
        delta.domain_id,
        tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES
    );
    assert_eq!(delta.base_revision.checked_add(1), Some(delta.new_revision));
    let notice = tutorial_notices::decode_tutorial_notice(delta.payload)
        .map_err(|error| format!("invalid discovery notice: {error:?}"))?;
    assert_eq!(
        notice,
        tutorial_notices::TutorialNotice::StatusText(DISCOVERY_NOTICE.into())
    );
    #[cfg(bevy_shell)]
    crate::bevy_shell::assert_w12_native_render(
        &[
            (
                Intent::Query,
                &replies.atlas_open,
                &replies.progress,
                "Found 6/7",
                "Cyclopedia map updated",
                None,
            ),
            (
                Intent::Query,
                &replies.atlas_open,
                &replies.complete,
                "Found 7/7 | Area 3%",
                "Cyclopedia map updated",
                None,
            ),
            (
                Intent::Find,
                &replies.atlas_open,
                &replies.find,
                "Found 7/7 | Area 3%",
                "Cyclopedia map updated",
                None,
            ),
            (
                Intent::Start,
                &replies.atlas_open,
                &replies.start,
                "",
                "Area already discovered",
                None,
            ),
            (
                Intent::Query,
                &replies.relog_atlas,
                &replies.relog,
                "Found 7/7 | Area 3%",
                "Cyclopedia map updated",
                Some((&replies.relog_speed, "+0")),
            ),
            (
                Intent::Query,
                &replies.earned_atlas,
                &replies.earned_map,
                "Found 7/7 | Area 100%",
                "Cyclopedia map updated",
                Some((&replies.earned_speed, "+100")),
            ),
        ],
        oteryn_session::AppliedDelta {
            server_sequence: sequence,
            base_revision: delta.base_revision,
            new_revision: delta.new_revision,
            value: notice,
        },
        "Subarea discovered! All seven points of interest found.\r\n",
    )?;

    let (query, speed_request) = queued_requests(Intent::Query)?;
    assert_eq!((query.capability, query.kind), (57, 72));
    assert!(query.payload.is_empty());
    let find = queued_request(Intent::Find)?;
    assert_eq!((find.capability, find.kind), (57, 73));
    assert_eq!(find.payload, [3, 1, 0, 0, 0, 0, 0, 0, 0]);
    let start = queued_request(Intent::Start)?;
    assert_eq!(start.payload, [1, 1, 0, 0, 0, 0, 0, 0, 0]);

    let mut panel = pending(72);
    assert!(panel.map.is_none());
    let mut observation = Vec::new();
    for (response, prefix, feedback) in [
        (&replies.query, "query", "Cyclopedia map updated"),
        (&replies.progress, "progress", "Cyclopedia map updated"),
        (
            &replies.complete,
            "complete",
            "Subarea discovered! All seven points of interest found.",
        ),
    ] {
        let state = decode(response)?;
        panel.pending = true;
        panel.pending_kind = 72;
        apply(&mut panel, &query, response);
        assert!(!panel.pending);
        assert_eq!(panel.feedback, feedback);
        assert_eq!(panel.summary, summary(expected, prefix)?);
        assert_eq!(panel.map.as_ref(), Some(&state));
        observation.push(state);
    }
    let fresh_state = decode(&replies.relog)?;
    discovery_transition(
        &observation[0],
        &observation[1],
        &observation[2],
        &fresh_state,
    )?;
    let confirmed = panel.summary.clone();
    let complete = observation.pop().ok_or("missing completion observation")?;

    assert_find_reply(&find, &replies.find, &complete, &summary(expected, "find")?);
    assert_eq!(decode(&replies.find)?, complete);

    let mut already_discovered = complete.clone();
    already_discovered.code = 3;
    assert_eq!(decode(&replies.start)?, already_discovered);
    let mut start_panel = pending(query.kind);
    let partial = &observation[1];
    let partial_summary = summary(expected, "progress")?;
    apply(&mut start_panel, &query, &replies.progress);
    assert_eq!(start_panel.map.as_ref(), Some(partial));
    assert_eq!(start_panel.summary, partial_summary);
    assert!(start_panel.begin(start.kind));
    assert_preserved_reply(
        &mut start_panel,
        &start,
        &replies.start,
        "Area already discovered",
        partial,
        &partial_summary,
    );

    assert_eq!(replies.refused.status, CommandStatus::Rejected);
    assert!(replies.refused.payload.is_empty());
    let mut malformed = queued_request(Intent::Start)?;
    malformed.payload[1] = 2;
    panel.pending = true;
    panel.pending_kind = malformed.kind;
    assert_preserved_reply(
        &mut panel,
        &malformed,
        &replies.refused,
        "The server refused the request",
        &complete,
        &confirmed,
    );

    assert_map_reply_guards(&query, &replies.complete, partial, &partial_summary);

    let mut fresh_panel = pending(72);
    assert!(fresh_panel.map.is_none());
    apply(&mut fresh_panel, &query, &replies.relog);
    assert!(!fresh_panel.pending);
    assert_eq!(fresh_panel.feedback, "Cyclopedia map updated");
    assert_eq!(fresh_panel.summary, summary(expected, "relog")?);
    assert_eq!(fresh_panel.map.as_ref(), Some(&fresh_state));
    assert_eq!(fresh_state.area_percent, 3);
    assert_eq!(replies.relog_speed.status, CommandStatus::Accepted);
    assert_eq!(replies.relog_speed.payload, [0, 0]);
    fresh_panel.speed_pending = true;
    fresh_panel.speed_bonus = 100;
    apply(&mut fresh_panel, &speed_request, &replies.relog_speed);
    assert!(!fresh_panel.speed_pending);
    assert_eq!(fresh_panel.speed_bonus, 0);
    assert_eq!(fresh_panel.map.as_ref(), Some(&fresh_state));
    Ok(())
}

fn assert_find_reply(
    request: &FeatureCommand,
    response: &GatedCommandResult,
    expected_map: &wire::MapResult,
    expected_summary: &str,
) {
    let mut panel = pending(request.kind);
    assert!(panel.map.is_none());
    assert!(panel.summary.is_empty());
    apply(&mut panel, request, response);
    assert!(!panel.pending);
    assert_eq!(panel.feedback, "Cyclopedia map updated");
    assert_eq!(panel.summary, expected_summary);
    assert_eq!(panel.map.as_ref(), Some(expected_map));
}

fn assert_preserved_reply(
    panel: &mut Panel,
    request: &FeatureCommand,
    response: &GatedCommandResult,
    feedback: &str,
    expected_map: &wire::MapResult,
    expected_summary: &str,
) {
    assert!(panel.pending);
    assert_eq!(panel.pending_kind, request.kind);
    assert_ne!(panel.feedback, feedback);
    apply(panel, request, response);
    assert!(!panel.pending);
    assert_eq!(panel.feedback, feedback);
    assert_eq!(panel.map.as_ref(), Some(expected_map));
    assert_eq!(panel.summary, expected_summary);
}

fn queued_request(intent: Intent) -> Result<FeatureCommand, Error> {
    Ok(queued_requests(intent)?.0)
}

fn queued_requests(intent: Intent) -> Result<(FeatureCommand, FeatureCommand), Error> {
    use crate::{
        combat_input::PlayCommand,
        play::{mailbox::lock, play_channel},
    };
    let (link, mut queue, _) = play_channel();
    lock(&link.mailbox).properties.cyclopedia_map.selected = true;
    link.cyclopedia_map_open();
    link.cyclopedia_map_request(intent);
    let PlayCommand::Feature(request) = queue.try_recv()? else {
        return Err("missing Cyclopedia panel command".into());
    };
    let PlayCommand::Feature(speed) = queue.try_recv()? else {
        return Err("missing accompanying Cyclopedia speed query".into());
    };
    assert_eq!(
        (speed.capability, speed.kind),
        (57, wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY)
    );
    assert!(speed.payload.is_empty());
    assert!(queue.try_recv().is_err());
    Ok((request, speed))
}

fn decode(reply: &GatedCommandResult) -> Result<wire::MapResult, Error> {
    if reply.status != CommandStatus::Accepted {
        return Err("captured map command was not accepted".into());
    }
    wire::decode_result(&reply.payload).map_err(|error| format!("{error:?}").into())
}

fn discovery_transition(
    initial: &wire::MapResult,
    partial: &wire::MapResult,
    complete: &wire::MapResult,
    relog: &wire::MapResult,
) -> Result<(), Error> {
    if initial.code != 0
        || initial.discovered
        || initial.found != 0
        || partial.code != 0
        || partial.discovered
        || partial.found != 6
        || initial.area_percent != partial.area_percent
        || partial.revision <= initial.revision
        || complete.code != 0
        || !complete.discovered
        || complete.found != 7
        || complete.area_percent <= partial.area_percent
        || complete.revision <= partial.revision
        || !complete.visible.is_empty()
    {
        return Err("W12 replay lacks an observed zero-to-seven discovery transition".into());
    }
    let mut expected = complete.clone();
    expected.revision = relog.revision;
    if *relog != expected || relog.revision < complete.revision {
        return Err("W12 replay lacks an exact retained discovery after relog".into());
    }
    Ok(())
}

#[test]
fn w12_audit_rejects_stationary_frames_and_relog_reset() -> Result<(), Error> {
    let fixture = control_replies()?;
    let initial = decode(&fixture.query)?;
    let partial = decode(&fixture.progress)?;
    let complete = decode(&fixture.complete)?;
    let relog = decode(&fixture.relog)?;
    discovery_transition(&initial, &partial, &complete, &relog)?;
    assert!(discovery_transition(&initial, &initial, &initial, &initial).is_err());
    let request = queued_request(Intent::Query)?;
    let partial_summary = summary(&fixture.expected, "progress")?;
    let find = queued_request(Intent::Find)?;
    assert_find_reply(
        &find,
        &fixture.find,
        &complete,
        &summary(&fixture.expected, "find")?,
    );
    let start = queued_request(Intent::Start)?;
    let mut panel = pending(start.kind);
    panel.map = Some(partial.clone());
    panel.summary = partial_summary.clone();
    assert_preserved_reply(
        &mut panel,
        &start,
        &fixture.start,
        "Area already discovered",
        &partial,
        &partial_summary,
    );
    assert_map_reply_guards(&request, &fixture.complete, &partial, &partial_summary);
    let mut reset = relog;
    reset.discovered = false;
    reset.found = 0;
    assert!(discovery_transition(&initial, &partial, &complete, &reset).is_err());
    Ok(())
}

fn assert_map_reply_guards(
    request: &FeatureCommand,
    completion: &GatedCommandResult,
    partial: &wire::MapResult,
    partial_summary: &str,
) {
    // Fault-inject only the captured completion response. The ordinary live
    // scenario above continues to use the original replies byte-for-byte.
    let mut truncated = completion.clone();
    assert!(truncated.payload.pop().is_some());
    let mut rejected = completion.clone();
    rejected.status = CommandStatus::Rejected;
    let responses = [
        (truncated, "Invalid cyclopedia map reply"),
        (rejected, "The server refused the request"),
    ];
    for (response, feedback) in responses {
        let mut panel = pending(request.kind);
        panel.map = Some(partial.clone());
        panel.summary = partial_summary.to_owned();
        assert_preserved_reply(
            &mut panel,
            request,
            &response,
            feedback,
            partial,
            partial_summary,
        );
    }
}
