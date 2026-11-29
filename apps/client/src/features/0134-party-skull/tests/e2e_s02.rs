//! Replay original S02 icon query replies and unsolicited visibility sidecars.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox,
    feature_0134_party_skull::input,
    mailbox::{SharedMailbox, lock},
};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path};

type Error = Box<dyn std::error::Error>;

struct Replay {
    invited: Vec<u8>,
    member: Vec<u8>,
    leader: Vec<u8>,
    expected: String,
    extra: BTreeMap<&'static str, Vec<u8>>,
}

fn value<'a>(text: &'a str, key: &str) -> Result<&'a str, Error> {
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected line {key} absent").into())
}

fn identity(text: &str) -> Result<[u8; 16], Error> {
    let mut out = [0u8; 16];
    if text.len() != 32 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("identity must have 32 hex digits".into());
    }
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)?;
    }
    Ok(out)
}

fn icon(entity: ([u8; 16], u64), shield: u8, skull: u8) -> wire::PartyIcon {
    wire::PartyIcon {
        entity: oteryn_client_runtime::party::EntityRef {
            identity: entity.0,
            generation: entity.1,
        },
        shield,
        skull,
    }
}

fn load_capture(root: &Path) -> Result<Replay, Error> {
    Ok(Replay {
        invited: fs::read(root.join("s02-invited.bin"))?,
        member: fs::read(root.join("s02-member.bin"))?,
        leader: fs::read(root.join("s02-leader.bin"))?,
        expected: fs::read_to_string(root.join("s02-expected.txt"))?,
        extra: [
            "invitee",
            "member_push",
            "leader_push",
            "relog_leader",
            "relog_peer",
        ]
        .into_iter()
        .map(|view| Ok((view, fs::read(root.join(format!("s02-{view}.bin")))?)))
        .collect::<Result<_, Error>>()?,
    })
}

fn fixture() -> Result<Replay, Error> {
    let peer = ([0x11; 16], 3);
    let leader = ([0x22; 16], 5);
    let encode =
        |icons: &[wire::PartyIcon]| wire::encode_party_icons(icons).map_err(|e| format!("{e:?}"));
    let mut expected = format!(
        "peer_identity={0}\npeer_generation=3\nleader_identity={1}\nleader_generation=5\ninvited_shield=2\ninvited_skull=0\nmember_shield=3\nmember_skull=0\nleader_shield=4\nleader_skull=0\ninvited_session={0}\nmember_session={0}\nleader_session={1}\ninvited_command=2\nmember_command=3\nleader_command=2\ninvited_sequence=4\nmember_sequence=5\nleader_sequence=4\ninvited_status=1\nmember_status=1\nleader_status=1\n\n",
        "11".repeat(16),
        "22".repeat(16)
    );
    for (view, icons) in [
        ("invited", [(peer, 2, 0), (leader, 0, 3)]),
        ("member", [(peer, 3, 0), (leader, 4, 3)]),
        ("leader", [(peer, 3, 0), (leader, 4, 0)]),
    ] {
        for (who, shield, skull) in icons {
            let hex: String = who.0.iter().map(|byte| format!("{byte:02x}")).collect();
            writeln!(
                expected,
                "{view}\t{hex}\t{}\t{shield}\t{skull}\t{}",
                who.1,
                line(who, shield, skull)
            )?;
        }
    }
    Ok(Replay {
        invited: encode(&[icon(peer, 2, 0), icon(leader, 0, 3)])?,
        member: encode(&[icon(peer, 3, 0), icon(leader, 4, 3)])?,
        leader: encode(&[icon(peer, 3, 0), icon(leader, 4, 0)])?,
        expected,
        extra: BTreeMap::new(),
    })
}

const SHIELDS: [&str; 12] = [
    "None",
    "Invitation yellow",
    "Invitation blue",
    "Member",
    "Leader",
    "Shared member",
    "Shared leader",
    "Inactive blinking member",
    "Inactive blinking leader",
    "Inactive member",
    "Inactive leader",
    "Outsider gray",
];

fn line(who: ([u8; 16], u64), shield: u8, skull: u8) -> String {
    let skulls = ["None", "Yellow", "Green", "White", "Red", "Black", "Orange"];
    format!(
        "Entity {:02x?} / {} | Shield: {} | Skull: {}",
        who.0,
        who.1,
        SHIELDS[usize::from(shield)],
        skulls[usize::from(skull)]
    )
}

#[derive(Default)]
struct ExpectedView<'a> {
    icons: Vec<wire::PartyIcon>,
    summaries: Vec<&'a str>,
}

fn expected_views(rows: &str) -> Result<BTreeMap<&str, ExpectedView<'_>>, Error> {
    let mut views = BTreeMap::<_, ExpectedView<'_>>::new();
    for (index, row) in rows.lines().enumerate() {
        let fields: Vec<_> = row.split('\t').collect();
        let [view, id, generation, shield, skull, summary] = fields.as_slice() else {
            return Err(format!("invalid S02 icon row {}: {row}", index + 1).into());
        };
        if !matches!(
            *view,
            "invited"
                | "member"
                | "leader"
                | "invitee"
                | "member_push"
                | "leader_push"
                | "relog_leader"
                | "relog_peer"
        ) {
            return Err(format!("unknown S02 view {view}").into());
        }
        let expected = views.entry(*view).or_default();
        let who = (identity(id)?, generation.parse()?);
        let shield: u8 = shield.parse()?;
        let skull: u8 = skull.parse()?;
        if usize::from(shield) >= SHIELDS.len() || skull > 6 {
            return Err(format!("invalid S02 icon codes in {view}: {shield}/{skull}").into());
        }
        assert_eq!(*summary, line(who, shield, skull), "{view} capture summary");
        expected.icons.push(icon(who, shield, skull));
        expected.summaries.push(summary);
    }
    Ok(views)
}

#[test]
#[ignore = "requires a fresh live S02 capture"]
fn e2e_s02_replays_party_shields_and_skulls() -> Result<(), Error> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S02 live capture directory absent")?;
    replay_party_shields_and_skulls(&load_capture(Path::new(&root))?, true)
}

#[test]
fn e2e_s02_replays_two_icons_from_capture_files() -> Result<(), Error> {
    let capture = tempfile::tempdir()?;
    let fixture = fixture()?;
    let root = capture.path();
    fs::write(root.join("s02-invited.bin"), fixture.invited)?;
    fs::write(root.join("s02-member.bin"), fixture.member)?;
    fs::write(root.join("s02-leader.bin"), fixture.leader)?;
    fs::write(root.join("s02-expected.txt"), fixture.expected)?;
    assert!(
        load_capture(root).is_err(),
        "missing automatic frames must fail"
    );
    let capture = Replay {
        invited: fs::read(root.join("s02-invited.bin"))?,
        member: fs::read(root.join("s02-member.bin"))?,
        leader: fs::read(root.join("s02-leader.bin"))?,
        expected: fs::read_to_string(root.join("s02-expected.txt"))?,
        extra: BTreeMap::new(),
    };
    replay_party_shields_and_skulls(&capture, false)
}

fn replay_party_shields_and_skulls(replay: &Replay, live: bool) -> Result<(), Error> {
    let (roles, rows) = replay
        .expected
        .split_once("\n\n")
        .ok_or("S02 icon rows absent")?;
    let views = expected_views(rows)?;
    let peer = (
        identity(value(roles, "peer_identity")?)?,
        value(roles, "peer_generation")?.parse::<u64>()?,
    );
    let leader = (
        identity(value(roles, "leader_identity")?)?,
        value(roles, "leader_generation")?.parse::<u64>()?,
    );

    let receipt = |view: &str| -> Result<([u8; 16], u64, u64), Error> {
        Ok((
            identity(value(roles, &format!("{view}_session"))?)?,
            value(roles, &format!("{view}_command"))?.parse()?,
            value(roles, &format!("{view}_sequence"))?.parse()?,
        ))
    };
    let invited = receipt("invited")?;
    let member = receipt("member")?;
    let leader_receipt = receipt("leader")?;
    assert_eq!(invited.0, member.0);
    assert_ne!(leader_receipt.0, member.0);
    assert!(invited.1 < member.1 && invited.2 < member.2);

    // The inviter's second reply must replace the already displayed invitation.
    let inviter_mailbox = SharedMailbox::default();
    let invitee_mailbox = SharedMailbox::default();
    let mut cases = vec![("invited", replay.invited.as_slice(), &inviter_mailbox)];
    let fresh_leader = SharedMailbox::default();
    let fresh_peer = SharedMailbox::default();
    if live {
        let (invitee, member_push, leader_push) = (
            receipt("invitee")?,
            receipt("member_push")?,
            receipt("leader_push")?,
        );
        assert_eq!(invitee.0, leader_receipt.0);
        assert_eq!(member_push.0, invited.0);
        assert_eq!(leader_push.0, invitee.0);
        assert!(invited.2 < member_push.2 && member_push.2 < member.2);
        assert!(invitee.2 < leader_push.2 && leader_push.2 < leader_receipt.2);
        let fresh = [receipt("relog_leader")?.0, receipt("relog_peer")?.0];
        assert_ne!(fresh[0], fresh[1]);
        assert!(fresh.iter().all(|id| *id != invited.0 && *id != invitee.0));
        for (view, mailbox) in [
            ("invitee", &invitee_mailbox),
            ("member_push", &inviter_mailbox),
            ("leader_push", &invitee_mailbox),
        ] {
            cases.push((view, replay.extra[view].as_slice(), mailbox));
        }
    }
    cases.extend([
        ("member", replay.member.as_slice(), &inviter_mailbox),
        ("leader", replay.leader.as_slice(), &invitee_mailbox),
    ]);
    if live {
        cases.extend([
            (
                "relog_leader",
                replay.extra["relog_leader"].as_slice(),
                &fresh_leader,
            ),
            (
                "relog_peer",
                replay.extra["relog_peer"].as_slice(),
                &fresh_peer,
            ),
        ]);
    }
    for (view, bytes, mailbox) in cases {
        let expected = views
            .get(view)
            .ok_or_else(|| format!("S02 {view} icon rows absent"))?;
        let push = matches!(view, "member_push" | "leader_push");
        let (session, command_id, server_sequence) = receipt(view)?;
        assert_ne!(session, [0; 16]);
        assert!(server_sequence > 0);
        let status = value(roles, &format!("{view}_status"))?.parse::<u32>()?;
        match view {
            "invited" => assert!(expected.icons.contains(&icon(peer, 2, 0))),
            "invitee" => assert!(expected.icons.contains(&icon(leader, 1, 0))),
            "relog_leader" | "relog_peer" => {
                assert_eq!(expected.icons.len(), 2);
                assert!(
                    expected
                        .icons
                        .iter()
                        .all(|icon| icon.shield == 0 && icon.skull == 0)
                );
            }
            _ => {
                assert!(expected.icons.contains(&icon(peer, 3, 0)));
                if live {
                    assert!(expected.icons.contains(&icon(leader, 4, 0)));
                }
            }
        }
        if push {
            assert_eq!((command_id, status), (0, 0));
            replay_push(mailbox, bytes, server_sequence)?;
            check_panel(mailbox, view, expected)?;
            continue;
        }
        assert!(command_id > 0);
        assert_eq!(status, CommandStatus::Accepted as u32);
        let (commands, mut requests) = tokio::sync::mpsc::unbounded_channel();
        {
            let mut shared = lock(mailbox);
            shared.properties.party_skull.selected = true;
            input::submit(&mut shared, &commands, Intent::Query);
            assert!(shared.properties.party_skull.pending);
        }
        let PlayCommand::Feature(query) = requests.try_recv()? else {
            return Err("S02 input handler sent the wrong command variant".into());
        };
        assert_eq!(
            (query.capability, query.kind, query.payload.as_slice()),
            (134, 155, [].as_slice())
        );
        let result = if live {
            use oteryn_protocol_oteryn::{
                Direction, MessageType, decode_command_result, decode_wire_envelope,
            };

            let frame = decode_wire_envelope(bytes)?;
            frame.validate(Direction::ServerToClient, true)?;
            assert_eq!(frame.message_type(), MessageType::CommandResult);
            assert_eq!(frame.server_sequence(), server_sequence);
            let result = decode_command_result(frame.payload())?;
            assert_eq!(result.command_id, command_id);
            assert_eq!(result.status, CommandStatus::Accepted);
            GatedCommandResult {
                command_id: result.command_id,
                server_sequence: frame.server_sequence(),
                status: result.status,
                payload: result.payload.to_vec(),
            }
        } else {
            GatedCommandResult {
                command_id,
                server_sequence,
                status: CommandStatus::Accepted,
                payload: bytes.to_vec(),
            }
        };
        Outbox(mailbox.clone()).properties_result(&query, &result);
        check_panel(mailbox, view, expected)?;
    }
    Ok(())
}

fn replay_push(mailbox: &SharedMailbox, bytes: &[u8], sequence: u64) -> Result<(), Error> {
    use oteryn_protocol_oteryn::{
        Direction, MessageType, decode_state_delta, decode_wire_envelope,
        world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        world_spatial_entities::{
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, EntityFields,
            decode_world_spatial_entities_delta_with_icons,
        },
    };

    let envelope = decode_wire_envelope(bytes)?;
    envelope.validate(Direction::ServerToClient, true)?;
    if envelope.message_type() != MessageType::StateDelta || envelope.server_sequence() != sequence
    {
        return Err("S02 expected the original automatic state-delta envelope".into());
    }
    let delta = decode_state_delta(envelope.payload())?;
    if delta.domain_id != STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
        || delta.delta_type != DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2
    {
        return Err("S02 expected a visibility delta".into());
    }
    let (_, _, icons) = decode_world_spatial_entities_delta_with_icons(
        delta.payload,
        EntityFields::selected(&[wire::CAPABILITY_PARTY_SKULL_V1]),
    )
    .map_err(|error| format!("S02 invalid visibility delta: {error:?}"))?;
    Outbox(mailbox.clone()).push(vec![oteryn_session::SessionEvent::PartyIcons(
        oteryn_session::AppliedDelta {
            server_sequence: sequence,
            base_revision: delta.base_revision,
            new_revision: delta.new_revision,
            value: icons.ok_or("S02 missing party icon sidecar")?,
        },
    )]);
    Ok(())
}

fn check_panel(
    mailbox: &SharedMailbox,
    view: &str,
    expected: &ExpectedView<'_>,
) -> Result<(), Error> {
    let shared = lock(mailbox);
    let panel = &shared.properties.party_skull;
    if panel.pending
        || panel.feedback != "Party icons updated"
        || panel.icons != expected.icons
        || panel.summary != expected.summaries.join("\r\n")
    {
        return Err(format!(
            "S02 {view} unexpected panel icons or summary: {:?}",
            panel.summary
        )
        .into());
    }
    Ok(())
}

#[test]
fn automatic_join_rejects_query_substitution_and_checks_yellow_to_leader() -> Result<(), Error> {
    use oteryn_protocol_oteryn::{
        encode_command_result, encode_state_delta,
        world_spatial::ActorPosition,
        world_spatial_entities::{DeltaSidecar, encode_world_spatial_entities_sidecar_delta},
    };

    let mailbox = SharedMailbox::default();
    lock(&mailbox).properties.party_skull.selected = true;
    let inviter = ([0x22; 16], 5);
    let yellow = icon(inviter, 1, 0);
    let yellow_line = line(inviter, 1, 0);
    let yellow_view = ExpectedView {
        icons: vec![yellow],
        summaries: vec![&yellow_line],
    };
    let joined = icon(inviter, 4, 0);
    let joined_line = line(inviter, 4, 0);
    let joined_view = ExpectedView {
        icons: vec![joined],
        summaries: vec![&joined_line],
    };
    let delta = |sequence, icons: Vec<_>| -> Result<Vec<u8>, Error> {
        let payload = encode_world_spatial_entities_sidecar_delta(
            [1; 32],
            ActorPosition {
                x: 10,
                y: 10,
                floor: 7,
            },
            &DeltaSidecar::PartyIcons(icons),
        )
        .map_err(|error| format!("{error:?}"))?;
        Ok(encode_state_delta(
            1,
            sequence,
            1,
            sequence - 1,
            sequence,
            2,
            &payload,
        )?)
    };
    replay_push(&mailbox, &delta(4, vec![yellow])?, 4)?;
    check_panel(&mailbox, "invitee", &yellow_view)?;
    {
        let mut view = lock(&mailbox);
        view.properties.party_skull.summary = yellow_line.replace("yellow", "blue");
    }
    assert!(check_panel(&mailbox, "invitee", &yellow_view).is_err());
    let payload = wire::encode_party_icons(&[joined]).map_err(|error| format!("{error:?}"))?;
    let query = encode_command_result(1, 5, 3, CommandStatus::Accepted, &payload)?;
    assert!(replay_push(&mailbox, &query, 5).is_err());
    assert!(check_panel(&mailbox, "leader_push", &joined_view).is_err());
    replay_push(&mailbox, &delta(5, vec![joined])?, 5)?;
    check_panel(&mailbox, "leader_push", &joined_view)
}

#[test]
fn refused_and_malformed_icon_replies_preserve_the_panel() -> Result<(), Error> {
    let replay = fixture()?;
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let query = command(&panel, Intent::Query)?;
    let result = |status, payload: &[u8]| GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload: payload.to_vec(),
    };
    assert!(oteryn_client_ui::party_skull::request(
        &mut panel, query.kind
    ));
    apply(
        &mut panel,
        &query,
        &result(CommandStatus::Accepted, &replay.member),
    );
    let before = (panel.icons.clone(), panel.summary.clone());
    for (status, payload, feedback) in [
        (
            CommandStatus::Rejected,
            replay.invited.as_slice(),
            "The server refused the request",
        ),
        (
            CommandStatus::Accepted,
            &replay.invited[..replay.invited.len() - 1],
            "Invalid party icons reply",
        ),
    ] {
        assert!(oteryn_client_ui::party_skull::request(
            &mut panel, query.kind
        ));
        apply(&mut panel, &query, &result(status, payload));
        assert_eq!(panel.feedback, feedback);
        assert_eq!((&panel.icons, &panel.summary), (&before.0, &before.1));
    }
    Ok(())
}
