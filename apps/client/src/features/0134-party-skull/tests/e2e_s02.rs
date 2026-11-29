//! Replay original S02 icon query replies and unsolicited visibility sidecars.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox,
    feature_0134_party_skull::input,
    mailbox::{SharedMailbox, lock},
};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use sha2::{Digest, Sha256};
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

const CAPTURE_FILES: [&str; 11] = [
    "s02-invited.bin",
    "s02-member.bin",
    "s02-leader.bin",
    "s02-invitee.bin",
    "s02-member_push.bin",
    "s02-leader_push.bin",
    "s02-relog_leader.bin",
    "s02-relog_peer.bin",
    "s02-expected.txt",
    "s02-inviter_pending_push.bin",
    "s02-invitee_pending_push.bin",
];

fn capture_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn captured_file(root: &Path, name: &str, digest: &str) -> Result<Vec<u8>, Error> {
    let bytes = fs::read(root.join(name))?;
    if capture_digest(&bytes) != digest {
        return Err(format!("S02 {name} differs from the live capture").into());
    }
    Ok(bytes)
}

fn load_capture(root: &Path, digests: &str) -> Result<Replay, Error> {
    let digests: Vec<_> = digests.split(':').collect();
    if digests.len() != CAPTURE_FILES.len() {
        return Err("S02 expected one live digest per file".into());
    }
    let [
        invited,
        member,
        leader,
        invitee,
        member_push,
        leader_push,
        relog_leader,
        relog_peer,
        expected,
        inviter_pending,
        invitee_pending,
    ] = CAPTURE_FILES
        .into_iter()
        .zip(digests)
        .map(|(name, digest)| captured_file(root, name, digest))
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| "S02 wrong live capture count")?;
    Ok(Replay {
        invited,
        member,
        leader,
        expected: String::from_utf8(expected)?,
        extra: BTreeMap::from([
            ("invitee", invitee),
            ("member_push", member_push),
            ("leader_push", leader_push),
            ("relog_leader", relog_leader),
            ("relog_peer", relog_peer),
            ("inviter_pending_push", inviter_pending),
            ("invitee_pending_push", invitee_pending),
        ]),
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
    let digests = std::env::var("S02_CAPTURE_DIGESTS")?;
    replay_party_shields_and_skulls(&load_capture(Path::new(&root), &digests)?, true)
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
    let mut digests = Vec::new();
    for name in &CAPTURE_FILES[..3] {
        digests.push(capture_digest(&fs::read(root.join(name))?));
    }
    digests.resize(CAPTURE_FILES.len(), String::new());
    assert!(
        load_capture(root, &digests.join(":")).is_err(),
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

#[test]
fn live_capture_digest_rejects_substituted_frames() -> Result<(), Error> {
    let capture = tempfile::tempdir()?;
    let name = CAPTURE_FILES[0];
    let digest = capture_digest(b"original");
    fs::write(capture.path().join(name), b"original")?;
    assert_eq!(captured_file(capture.path(), name, &digest)?, b"original");
    fs::write(capture.path().join(name), b"same-head substitute")?;
    assert!(captured_file(capture.path(), name, &digest).is_err());
    Ok(())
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
        if live {
            let exact = match view {
                "invited" => [icon(leader, 4, 0), icon(peer, 2, 0)],
                "invitee" => [icon(leader, 1, 0), icon(peer, 0, 0)],
                "relog_leader" | "relog_peer" => {
                    let fresh_leader = (
                        identity(value(roles, "fresh_leader_identity")?)?,
                        value(roles, "fresh_leader_generation")?.parse()?,
                    );
                    let fresh_peer = (
                        identity(value(roles, "fresh_peer_identity")?)?,
                        value(roles, "fresh_peer_generation")?.parse()?,
                    );
                    assert_ne!(fresh_leader, fresh_peer);
                    [icon(fresh_leader, 0, 0), icon(fresh_peer, 0, 0)]
                }
                _ => [icon(leader, 4, 0), icon(peer, 3, 0)],
            };
            assert_eq!(expected.icons.len(), exact.len(), "{view} icon count");
            assert!(
                exact.iter().all(|icon| expected.icons.contains(icon)),
                "{view} icon values"
            );
        } else if view == "invited" {
            assert!(expected.icons.contains(&icon(peer, 2, 0)));
        } else {
            assert!(expected.icons.contains(&icon(peer, 3, 0)));
        }
        if push {
            assert_eq!((command_id, status), (0, 0));
            replay_push(mailbox, bytes, server_sequence)?;
            check_panel(mailbox, view, expected)?;
            if live {
                check_rendered_shields(mailbox, expected)?;
            }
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
        if live && matches!(view, "member" | "leader") {
            // The session can publish a command reply before delivering a queued older event.
            let (pending_push, pending_query) = if view == "member" {
                ("inviter_pending_push", invited)
            } else {
                ("invitee_pending_push", receipt("invitee")?)
            };
            let pending = receipt(pending_push)?;
            assert_eq!(pending.0, session);
            assert_eq!(pending.1, 0);
            assert!(pending.2 < pending_query.2 && pending_query.2 < server_sequence);
            replay_push(mailbox, &replay.extra[pending_push], pending.2)?;
            check_panel(mailbox, view, expected)?;
        }
        if live {
            check_rendered_shields(mailbox, expected)?;
        }
    }
    Ok(())
}

// A headless shell tick consumes the same panel and emits the creature HUD sprites.
fn check_rendered_shields(
    mailbox: &SharedMailbox,
    expected: &ExpectedView<'_>,
) -> Result<(), Error> {
    use crate::play::{PlayLink, PlayView};
    use oteryn_renderer::TileCoord;
    use oteryn_session::{ActorPosition, EntityDetail, EntityKind, WorldSpatialEntity};

    // The native tick can poll for icons. Keep that query out of the replay mailbox.
    let render_mailbox = SharedMailbox::default();
    lock(&render_mailbox).properties.party_skull = lock(mailbox).properties.party_skull.clone();
    let (commands, _requests) = tokio::sync::mpsc::unbounded_channel();
    let link = PlayLink {
        owns_session: false,
        commands,
        mailbox: render_mailbox,
    };
    let entities = expected
        .icons
        .iter()
        .zip([3, 4])
        .map(|(icon, x)| WorldSpatialEntity {
            motion: None,
            entity: icon.entity,
            kind: EntityKind::Player,
            position: ActorPosition { x, y: 3, floor: 0 },
            display_name: None,
            detail: EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        })
        .collect();
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?.with_entities(entities)?;
    view.tick(&link)
        .map_err(|_| "S02 native presentation tick failed")?;
    let atlas = view.scene().atlas();
    let mut colors = Vec::new();
    for quad in view
        .scene()
        .sprites()
        .instances()
        .iter()
        .filter(|quad| quad.size == [1.5, 1.5])
    {
        let x = (quad.uv[0] * atlas.width() as f32) as usize;
        let y = (quad.uv[1] * atlas.height() as f32) as usize;
        let offset = (y * atlas.width() as usize + x) * 4;
        colors.push(
            atlas
                .rgba()
                .get(offset..offset + 3)
                .ok_or("S02 invalid shield sprite UV")?,
        );
    }
    let mut expected_colors = Vec::new();
    for icon in &expected.icons {
        let (color, pixels) = match icon.shield {
            0 => continue,
            1 => ([255, 255, 0], 18),
            2 => ([0, 0, 255], 18),
            3 => ([0, 0, 255], 36),
            4 => ([255, 255, 0], 36),
            _ => return Err("S02 unexpected shield in render oracle".into()),
        };
        expected_colors.extend(std::iter::repeat_n(color, pixels));
    }
    colors.sort_unstable();
    expected_colors.sort_unstable();
    assert_eq!(
        colors,
        expected_colors
            .iter()
            .map(|color| color.as_slice())
            .collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn invitation_shields_render_the_observer_relative_colors() -> Result<(), Error> {
    let mailbox = SharedMailbox::default();
    let leader = ([1; 16], 1);
    let peer = ([2; 16], 1);
    for icons in [
        vec![icon(leader, 1, 0), icon(peer, 0, 0)],
        vec![icon(leader, 4, 0), icon(peer, 2, 0)],
        vec![icon(leader, 4, 0), icon(peer, 3, 0)],
        vec![icon(leader, 0, 0), icon(peer, 0, 0)],
    ] {
        let expected = ExpectedView {
            icons,
            summaries: Vec::new(),
        };
        {
            let mut shared = lock(&mailbox);
            shared.properties.party_skull.selected = true;
            shared.properties.party_skull.icons = expected.icons.clone();
        }
        check_rendered_shields(&mailbox, &expected)?;
        assert!(
            !lock(&mailbox).properties.party_skull.pending,
            "rendering must not leave a query pending for the next replay frame"
        );
    }
    Ok(())
}

#[test]
fn delayed_pending_push_cannot_overwrite_joined_reply_for_either_observer() -> Result<(), Error> {
    let leader = ([1; 16], 1);
    let peer = ([2; 16], 1);
    for pending in [
        vec![icon(leader, 4, 0), icon(peer, 2, 0)],
        vec![icon(leader, 1, 0), icon(peer, 0, 0)],
    ] {
        let mailbox = SharedMailbox::default();
        let outbox = Outbox(mailbox.clone());
        let (commands, mut requests) = tokio::sync::mpsc::unbounded_channel();
        {
            let mut shared = lock(&mailbox);
            shared.properties.party_skull.selected = true;
            input::submit(&mut shared, &commands, Intent::Query);
        }
        let PlayCommand::Feature(query) = requests.try_recv()? else {
            return Err("S02 expected an icon query".into());
        };
        let joined = vec![icon(leader, 4, 0), icon(peer, 3, 0)];
        outbox.properties_result(
            &query,
            &GatedCommandResult {
                command_id: 3,
                server_sequence: 12,
                status: CommandStatus::Accepted,
                payload: wire::encode_party_icons(&joined).map_err(|error| format!("{error:?}"))?,
            },
        );
        deliver_icon_event(&outbox, 11, 1, 2, pending.clone());
        assert_eq!(lock(&mailbox).properties.party_skull.icons, joined);
        deliver_icon_event(&outbox, 13, 2, 3, pending.clone());
        assert_eq!(lock(&mailbox).properties.party_skull.icons, pending);
    }
    Ok(())
}

fn deliver_icon_event(
    outbox: &Outbox,
    sequence: u64,
    base: u64,
    new: u64,
    icons: Vec<wire::PartyIcon>,
) {
    outbox.push(vec![oteryn_session::SessionEvent::PartyIcons(
        oteryn_session::AppliedDelta {
            server_sequence: sequence,
            base_revision: base,
            new_revision: new,
            value: icons,
        },
    )]);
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
    deliver_icon_event(
        &Outbox(mailbox.clone()),
        sequence,
        delta.base_revision,
        delta.new_revision,
        icons.ok_or("S02 missing party icon sidecar")?,
    );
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
