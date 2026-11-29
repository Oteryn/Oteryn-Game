//! S02 replay: the server's party shield/skull icon replies (invited peer, joined member, leader)
//! applied by the production client reducer `apply`, requested through the input handler.
//!
//! Under `E2E_ALL_CAPTURE_DIR`, write raw query replies as `s02-invited.bin` (inviter during
//! invitation), `s02-member.bin` (inviter after join), and `s02-leader.bin` (peer after join).
//! In `s02-expected.txt`, keep the role keys `peer_identity`, `peer_generation`,
//! `leader_identity`, `leader_generation`, and `{invited,member,leader}_{shield,skull}`
//! as `key=value` lines alongside the session, command, sequence and status receipts.
//! Each icon gets one tab-separated row after the blank line.
//! `view<TAB>identity<TAB>generation<TAB>shield<TAB>skull<TAB>summary`.
//! Use view names `invited`, `member`, and `leader`, 32 hex digits for identity, and decimal
//! numbers for generation, shield, and skull. Within each view, preserve reply order.
//! Summary is the full English panel line for that icon, including spaces and punctuation,
//! e.g. `Entity [11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11] / 3 | Shield: Member | Skull: None`.
//! Use LF in the capture text. The panel joins its summary lines with CRLF.
//! The live replay requires E2E_ALL_CAPTURE_DIR. The file-format unit test uses its own fixture.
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

fn number(expected: &str, key: &str) -> Result<u8, Error> {
    Ok(value(expected, key)?.parse()?)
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
        if !matches!(*view, "invited" | "member" | "leader") {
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
    let capture = load_capture(root)?;
    assert!(replay_party_shields_and_skulls(&capture, true).is_err());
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
    for (view, bytes, who, expected_shield) in [
        ("invited", &replay.invited, peer, 2),
        ("member", &replay.member, peer, 3),
        ("leader", &replay.leader, leader, 4),
    ] {
        let expected = views
            .get(view)
            .ok_or_else(|| format!("S02 {view} icon rows absent"))?;
        let shield = number(roles, &format!("{view}_shield"))?;
        let skull = number(roles, &format!("{view}_skull"))?;
        assert_eq!(shield, expected_shield, "{view} role shield");
        assert!(
            expected.icons.contains(&icon(who, shield, skull)),
            "{view} role icon"
        );
        let (session, command_id, server_sequence) = receipt(view)?;
        assert_ne!(session, [0; 16]);
        assert!(command_id > 0 && server_sequence > 0);
        let status = value(roles, &format!("{view}_status"))?.parse::<u32>()?;
        assert_eq!(
            status,
            CommandStatus::Accepted as u32,
            "{view} receipt status"
        );
        let mailbox = if session == invited.0 {
            &inviter_mailbox
        } else {
            &invitee_mailbox
        };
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
        let shared = lock(mailbox);
        let panel = &shared.properties.party_skull;
        assert!(!panel.pending);
        assert_eq!(panel.feedback, "Party icons updated");
        assert_eq!(panel.icons, expected.icons, "{view} icons");
        assert_eq!(
            panel.summary,
            expected.summaries.join("\r\n"),
            "{view} summary"
        );
    }

    Ok(())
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
