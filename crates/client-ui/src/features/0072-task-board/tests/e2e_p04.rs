//! P04 replay: server TASK_BOARD replies (Query, then a refused StartWeekly) applied through the
//! production `full_request`, `apply_full_result` and `panel_text`.
use super::*;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use task_board::full::{Bounty, Reply, Weekly, decode_request, encode_reply};

type Error = Box<dyn std::error::Error>;
type MasterAssignments = (Vec<(String, u32, u32)>, Vec<(u32, u32, u32, bool)>);

struct MasterCapture {
    boundary: [GatedCommandResult; 3],
    assignments: MasterAssignments,
    availability: GatedCommandResult,
    carried: GatedCommandResult,
    depot_inbox: [GatedCommandResult; 2],
    locked: GatedCommandResult,
    relock: GatedCommandResult,
    mixed: GatedCommandResult,
    mixed_carried: u32,
    available_item: u32,
}

struct Captured {
    query: GatedCommandResult,
    refused: GatedCommandResult,
    readmission: GatedCommandResult,
    expected: String,
    master: Option<MasterCapture>,
}

fn fixture() -> Result<Captured, Error> {
    let weekly = Weekly {
        started: false,
        difficulty: 0,
        expanded: false,
        multiplier: 1,
        kill_experience: 0,
        delivery_experience: 0,
        pending_points: 0,
        pending_soulseals: 0,
        kills: Vec::new(),
        deliveries: Vec::new(),
    };
    let bounty = Bounty {
        elite: false,
        state: 0,
        difficulty: 0,
        selected: 0,
        current: 0,
        rerolls: 0,
        daily_reroll_at: 0,
        offers: Vec::new(),
        active: None,
        lists: Vec::new(),
    };
    let shop = shop_oracle()?
        .into_iter()
        .map(|(offer, _)| offer)
        .collect::<Vec<_>>();
    let reply = |refusal: u8| Reply {
        weekly_results: None,
        refusal,
        period: 2_913,
        points: 40,
        bounty_points: 7,
        soulseals: 2,
        weekly: weekly.clone(),
        bounty: bounty.clone(),
        talisman: Default::default(),
        shop: shop.clone(),
    };
    let encode = |reply: &Reply| encode_reply(reply).map_err(|e| format!("{e:?}"));
    Ok(Captured {
        query: result(CommandStatus::Accepted, &encode(&reply(0))?),
        refused: result(CommandStatus::Accepted, &encode(&reply(3))?),
        readmission: result(CommandStatus::Accepted, &encode(&reply(0))?),
        master: None,
        expected: "period=2913\npoints=40\nbounty_points=7\nsoulseals=2\nstarted=false\nkills=0\ndeliveries=0\nshop_count=24\nrefusal=3\n".into(),
    })
}

fn captured() -> Result<Captured, Error> {
    let path =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("live capture directory is required")?;
    let path = std::path::Path::new(&path);
    let binding = std::env::var("E2E_P04_BINDING")?;
    let (below, at) = binding.split_once(";at=").ok_or("missing Master binding")?;
    let mut sessions = std::collections::BTreeSet::new();
    let [query, refused, readmission] = read_boundary(
        path,
        below
            .strip_prefix("below=")
            .ok_or("missing refusal binding")?,
        ["p04-query.json", "p04-refused.json", "p04-readmission.json"],
        &mut sessions,
    )?;
    let (at, availability) = at
        .split_once(";availability=")
        .ok_or("missing availability binding")?;
    let (availability, carried) = availability
        .split_once(";carried=")
        .ok_or("missing carried binding")?;
    let (carried, mixed) = carried
        .split_once(";mixed=")
        .ok_or("missing mixed binding")?;
    let (mixed, relock) = mixed
        .split_once(";relock=")
        .ok_or("missing relock binding")?;
    let (relock, locked) = relock
        .split_once(";locked=")
        .ok_or("missing locked binding")?;
    let (carried_session, carried_frame) =
        carried.split_once(',').ok_or("missing carried session")?;
    if !is_uuid7(carried_session) || !sessions.insert(carried_session) {
        return Err("invalid carried session".into());
    }
    let (mixed_session, mixed) = mixed.split_once(',').ok_or("missing mixed session")?;
    let (mixed_frame, mixed_carried) = mixed.rsplit_once(',').ok_or("missing mixed count")?;
    let mixed = read_live_result(
        &path.join("p04-master-mixed.json"),
        mixed_session,
        mixed_frame,
    )?;
    let carried = read_live_result(
        &path.join("p04-master-carried.json"),
        carried_session,
        carried_frame,
    )?;
    let [
        (depot_command, depot_sequence, depot_frame),
        (inbox_command, inbox_sequence, inbox_frame),
    ]: [(u64, u64, serde_json::Value); 2] =
        serde_json::from_slice(&std::fs::read(path.join("p04-master-depot-inbox.json"))?)?;
    let depot = parse_live_result(
        &serde_json::to_vec(&depot_frame)?,
        carried_session,
        depot_command,
        depot_sequence,
    )?;
    let inbox = parse_live_result(
        &serde_json::to_vec(&inbox_frame)?,
        carried_session,
        inbox_command,
        inbox_sequence,
    )?;
    if !(carried.command_id < depot.command_id
        && depot.command_id < inbox.command_id
        && carried.server_sequence < depot.server_sequence
        && depot.server_sequence < inbox.server_sequence
        && depot.status == CommandStatus::Accepted
        && inbox.status == CommandStatus::Accepted)
    {
        return Err(
            "P04 Depot and Market Inbox replies were outside the carried session chain".into(),
        );
    }
    let start_session = at.split(',').next().ok_or("missing Master start session")?;
    let locked = read_live_result(&path.join("p04-master-locked.json"), start_session, locked)?;
    let (frame, item) = availability
        .rsplit_once(',')
        .ok_or("missing availability item")?;
    let boundary = read_boundary(
        path,
        at,
        [
            "p04-master-query.json",
            "p04-master-start.json",
            "p04-master-readmission.json",
        ],
        &mut sessions,
    )?;
    let relog_session = at.split(',').nth(1).ok_or("missing Master relog session")?;
    let relock = read_live_result(
        &path.join("p04-master-relog-locked.json"),
        relog_session,
        relock,
    )?;
    if Some(relock.command_id) != boundary[2].command_id.checked_add(1)
        || relock.server_sequence <= boundary[2].server_sequence
        || relock.status != CommandStatus::Accepted
        || mixed.status != CommandStatus::Accepted
        || Some(locked.command_id) != boundary[1].command_id.checked_add(1)
        || locked.server_sequence <= boundary[1].server_sequence
        || locked.status != CommandStatus::Accepted
        || carried.status != CommandStatus::Accepted
    {
        return Err("invalid Master lock or carried result".into());
    }
    let (session, frame) = frame
        .split_once(',')
        .ok_or("missing Stash readmission session")?;
    if !is_uuid7(session) || !sessions.insert(session) {
        return Err("P04 Stash readmission requires a distinct UUIDv7 session".into());
    }
    let availability =
        read_live_result(&path.join("p04-master-availability.json"), session, frame)?;
    if availability.status != CommandStatus::Accepted
        || mixed_session != session
        || Some(mixed.command_id) != availability.command_id.checked_add(1)
        || mixed.server_sequence <= availability.server_sequence
    {
        return Err("P04 Stash readmission Query was refused".into());
    }
    Ok(Captured {
        query,
        refused,
        readmission,
        master: Some(MasterCapture {
            boundary,
            assignments: serde_json::from_slice(&std::fs::read(
                path.join("p04-master-assignments.json"),
            )?)?,
            availability,
            carried,
            depot_inbox: [depot, inbox],
            locked,
            relock,
            mixed,
            mixed_carried: mixed_carried.parse()?,
            available_item: item.parse()?,
        }),
        expected: std::fs::read_to_string(path.join("p04-expected.txt"))?,
    })
}

fn read_boundary<'a>(
    path: &std::path::Path,
    binding: &'a str,
    names: [&str; 3],
    sessions: &mut std::collections::BTreeSet<&'a str>,
) -> Result<[GatedCommandResult; 3], Error> {
    let fields: Vec<_> = binding.split(',').collect();
    let [session, after, qid, qseq, sid, sseq, aid, aseq] = fields.as_slice() else {
        return Err("invalid P04 boundary binding".into());
    };
    if ![session, after]
        .into_iter()
        .all(|id| is_uuid7(id) && sessions.insert(*id))
    {
        return Err("P04 requires four distinct UUIDv7 sessions".into());
    }
    let query = read_live_result(&path.join(names[0]), session, &format!("{qid},{qseq}"))?;
    let start = read_live_result(&path.join(names[1]), session, &format!("{sid},{sseq}"))?;
    let relog = read_live_result(&path.join(names[2]), after, &format!("{aid},{aseq}"))?;
    assert_eq!(query.command_id.checked_add(1), Some(start.command_id));
    assert!(start.server_sequence > query.server_sequence);
    for frame in [&query, &start, &relog] {
        assert_eq!(frame.status, CommandStatus::Accepted);
    }
    Ok([query, start, relog])
}

fn is_uuid7(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes[14] == b'7'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
        && bytes.iter().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                *byte == b'-'
            } else {
                matches!(*byte, b'0'..=b'9' | b'a'..=b'f')
            }
        })
}

fn read_live_result(
    path: &std::path::Path,
    session: &str,
    frame: &str,
) -> Result<GatedCommandResult, Error> {
    let (command_id, server_sequence) = frame.split_once(',').ok_or("missing frame binding")?;
    parse_live_result(
        &std::fs::read(path)?,
        session,
        command_id.parse()?,
        server_sequence.parse()?,
    )
}

fn parse_live_result(
    bytes: &[u8],
    session: &str,
    command_id: u64,
    server_sequence: u64,
) -> Result<GatedCommandResult, Error> {
    use oteryn_protocol_oteryn::{
        Direction, MessageType, decode_command_result, decode_wire_envelope,
    };

    let capture: serde_json::Value = serde_json::from_slice(bytes)?;
    if capture.as_object().is_none_or(|object| object.len() != 2)
        || capture["game_session_id"].as_str() != Some(session)
    {
        return Err("P04 capture did not match the live session".into());
    }
    let wire: Vec<u8> = serde_json::from_value(capture["wire"].clone())?;
    let envelope = decode_wire_envelope(&wire)?;
    envelope.validate(Direction::ServerToClient, true)?;
    if envelope.message_type() != MessageType::CommandResult
        || server_sequence == 0
        || envelope.server_sequence() != server_sequence
    {
        return Err("P04 frame did not match the live result sequence".into());
    }
    let result = decode_command_result(envelope.payload())?;
    if command_id == 0 || result.command_id != command_id {
        return Err("P04 result did not match the live command".into());
    }
    Ok(GatedCommandResult {
        command_id,
        status: result.status,
        server_sequence,
        payload: result.payload.to_vec(),
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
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
#[ignore = "requires the live node-boot capture"]
fn e2e_p04_replays_query_and_refused_start_weekly() -> Result<(), Error> {
    let captured = captured()?;
    if captured.master.is_none() {
        return Err("P04 live capture is missing Master eligibility evidence".into());
    }
    verify_replay(captured)
}

fn verify_route(cmd: &oteryn_client_runtime::raw_feature::FeatureCommand) {
    assert_eq!((cmd.capability, cmd.kind), (72, 89));
}

fn shop_oracle() -> Result<Vec<(task_board::full::ShopOffer, &'static str)>, Error> {
    include_str!("p04_shop_oracle.txt")
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.splitn(7, ',').collect();
            let [index, kind, primary, secondary, addon, price, name] = fields.as_slice() else {
                return Err("malformed P04 shop oracle".into());
            };
            Ok((
                task_board::full::ShopOffer {
                    index: index.parse()?,
                    kind: kind.parse()?,
                    primary: primary.parse()?,
                    secondary: secondary.parse()?,
                    addon: addon.parse()?,
                    price: price.parse()?,
                    bought: false,
                },
                *name,
            ))
        })
        .collect()
}

fn verify_rendered_shop(text: &str, reply: &Reply) -> Result<(), Error> {
    let expected = shop_oracle()?;
    if !reply
        .shop
        .iter()
        .eq(expected.iter().map(|(offer, _)| offer))
    {
        return Err("P04 decoded shop differs from the authored catalogue".into());
    }
    let (_, shop) = text
        .split_once("\nTask shop\n")
        .ok_or("missing P04 shop heading")?;
    let (shop, _) = shop
        .split_once("\nBounty Talisman upgrade paths\n")
        .ok_or("missing P04 shop terminator")?;
    let expected = expected.into_iter().map(|(offer, label)| {
        let availability = match u64::from(offer.price).checked_sub(reply.points) {
            Some(shortfall) if shortfall > 0 => format!("{shortfall} points short"),
            _ => "Available — server confirms purchase".into(),
        };
        format!("Shop {} — {label}\n  Reward {} / {} (addon {})\n  {} task points — {availability}\n",
            offer.index + 1, offer.primary, offer.secondary, offer.addon, offer.price)
    }).collect::<String>();
    if shop != expected {
        let mismatch = shop
            .lines()
            .zip(expected.lines())
            .find(|(actual, wanted)| actual != wanted);
        return Err(match mismatch {
            Some((actual, wanted)) => format!("P04 shop expected {wanted:?}, rendered {actual:?}"),
            None => format!(
                "P04 shop expected {} lines, rendered {}",
                expected.lines().count(),
                shop.lines().count()
            ),
        }
        .into());
    }
    Ok(())
}

fn verify_master_experience(text: &str) -> Result<(), Error> {
    let summaries = text.lines().filter(|line| line.starts_with("Kill XP:"));
    if !summaries
        .eq(["Kill XP: 797603  Delivery XP: 797603  Pending points: 0  Pending soulseals: 0"])
    {
        return Err("P04 Master XP summary differs from the Global level-400 award".into());
    }
    Ok(())
}

fn verify_rendered_assignments(text: &str, assignments: &MasterAssignments) -> Result<(), Error> {
    let rendered = text.lines().filter(|line| {
        line.starts_with("Kill ") && !line.starts_with("Kill XP:") || line.starts_with("Delivery ")
    });
    let kills = assignments
        .0
        .iter()
        .enumerate()
        .map(|(i, (race, required, current))| {
            let race = if race.is_empty() {
                "Any creature".to_owned()
            } else {
                race.strip_prefix("oteryn:creature.")
                    .unwrap_or(race)
                    .replace('_', " ")
            };
            format!("Kill {}. {race}: {current}/{required}", i + 1)
        });
    let deliveries =
        assignments
            .1
            .iter()
            .enumerate()
            .map(|(i, (item, required, current, delivered))| {
                format!(
                    "Delivery {}. {item}: {current}/{required}  delivered: {delivered}",
                    i + 1
                )
            });
    if !rendered.eq(kills.chain(deliveries)) {
        return Err("P04 Master assignment text differs from the committed assignments".into());
    }
    Ok(())
}

fn verify_master_panel(
    panel: &TaskBoardPanel,
    assignments: &MasterAssignments,
) -> Result<(), Error> {
    if panel.pending {
        return Err("P04 Master panel stayed pending after its result".into());
    }
    let reply = panel.weekly.as_ref().ok_or("started Master board")?;
    let kills = reply
        .weekly
        .kills
        .iter()
        .map(|task| (&task.race, task.required, task.current));
    let deliveries = reply
        .weekly
        .deliveries
        .iter()
        .map(|task| (task.item, task.required, task.current, task.delivered));
    if !kills.eq(assignments
        .0
        .iter()
        .map(|(race, required, current)| (race, *required, *current)))
        || !deliveries.eq(assignments.1.iter().copied())
    {
        return Err("P04 Master panel assignments differ from the committed board".into());
    }
    Ok(())
}

fn verify_master_summary(text: &str, period: u64) -> Result<(), Error> {
    let heading = format!("Task Board — week {period}");
    if !text.lines().take(3).eq([
        heading.as_str(),
        "Points: 0  Bounty points: 0  Soulseals: 0",
        "Weekly: started true, difficulty 3, expanded false, multiplier 1",
    ]) {
        return Err(
            "P04 Master summary differs from the expected week, balances or weekly state".into(),
        );
    }
    Ok(())
}

const LOCKED_FEEDBACK: &str = "The server refused: task or bounty is not in the required state";

fn verify_feedback(panel: &TaskBoardPanel, expected: Option<&str>) -> Result<(), Error> {
    let text = panel_text(panel);
    let rendered = text
        .lines()
        .find(|line| line.starts_with("The server refused"));
    if panel.pending || panel.feedback != expected || rendered != expected {
        return Err("P04 Task Board feedback differs from the observed outcome".into());
    }
    Ok(())
}

#[test]
fn p04_feedback_rejects_wrong_lock_message_and_false_availability_refusal() -> Result<(), Error> {
    let mut panel = TaskBoardPanel::default();
    verify_feedback(&panel, None)?;
    assert!(verify_feedback(&panel, Some(LOCKED_FEEDBACK)).is_err());
    panel.feedback = Some(LOCKED_FEEDBACK);
    assert!(verify_feedback(&panel, None).is_err());
    Ok(())
}

fn verify_lock_replay(
    panel: &mut TaskBoardPanel,
    reply: &GatedCommandResult,
    active: &Reply,
    before: &str,
) -> Result<(), Error> {
    let request = full_request(panel, FullIntent::StartWeekly(2)).ok_or("Master lock request")?;
    verify_route(&request);
    let sent = decode_request(&request.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!((sent.action, sent.selection), (5, 2));
    apply_full_result(panel, reply);
    let mut expected_locked = active.clone();
    expected_locked.refusal = 2;
    assert_eq!(panel.weekly.as_ref(), Some(&expected_locked));
    verify_feedback(panel, Some(LOCKED_FEEDBACK))?;
    verify_locked_render(&panel_text(panel), before)
}

fn verify_locked_render(rendered: &str, before: &str) -> Result<(), Error> {
    if rendered.strip_suffix(LOCKED_FEEDBACK) != Some(before) {
        return Err("P04 lock refusal changed the rendered board".into());
    }
    Ok(())
}

#[test]
fn p04_lock_render_rejects_changed_content_with_correct_feedback() -> Result<(), Error> {
    let before = "Points: 0\n";
    verify_locked_render(&format!("{before}{LOCKED_FEEDBACK}"), before)?;
    assert!(verify_locked_render(&format!("Points: 1\n{LOCKED_FEEDBACK}"), before).is_err());
    Ok(())
}

fn verify_master_replay(master: MasterCapture, baseline: &Reply) -> Result<(), Error> {
    let [query, start, after] = master.boundary;
    let assignments = &master.assignments;
    let mut panel = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let request = full_request(&mut panel, FullIntent::Refresh).ok_or("Master query request")?;
    verify_route(&request);
    assert_eq!(
        decode_request(&request.payload).map_err(|e| format!("{e:?}"))?,
        task_board::full::Request::query()
    );
    apply_full_result(&mut panel, &query);
    assert_eq!(panel.weekly.as_ref(), Some(baseline));
    let start_click =
        weekly_start_click(&panel, Some(400), 3).ok_or("Master click at level 400")?;
    let request = full_request(&mut panel, start_click).ok_or("Master start request")?;
    verify_route(&request);
    let sent = decode_request(&request.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!((sent.action, sent.selection), (5, 3));
    apply_full_result(&mut panel, &start);
    verify_master_panel(&panel, assignments)?;
    let active = panel.weekly.clone().ok_or("started Master board")?;
    assert_eq!(
        (
            active.refusal,
            active.weekly.started,
            active.weekly.difficulty
        ),
        (0, true, 3)
    );
    assert_eq!(active.weekly.kills.len(), 6);
    assert_eq!(active.weekly.deliveries.len(), 6);
    assert!(panel.feedback.is_none());
    let started_text = panel_text(&panel);
    verify_lock_replay(&mut panel, &master.locked, &active, &started_text)?;
    let mut fresh = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let request =
        full_request(&mut fresh, FullIntent::Refresh).ok_or("Master readmission query request")?;
    verify_route(&request);
    assert_eq!(
        decode_request(&request.payload).map_err(|e| format!("{e:?}"))?,
        task_board::full::Request::query()
    );
    apply_full_result(&mut fresh, &after);
    verify_master_panel(&fresh, assignments)?;
    assert_eq!(fresh.weekly.as_ref(), Some(&active));
    assert!(!fresh.pending);
    assert!(fresh.feedback.is_none());
    let relog_text = panel_text(&fresh);
    verify_master_renderings(&started_text, &relog_text, baseline, assignments)?;

    verify_lock_replay(&mut fresh, &master.relock, &active, &relog_text)?;
    let required = active
        .weekly
        .deliveries
        .iter()
        .find(|task| task.item == master.available_item)
        .ok_or("P04 mixed delivery assignment absent")?
        .required;
    if master.mixed_carried < required {
        return Err("P04 mixed fixture must exercise above-requirement availability".into());
    }
    let mixed_count = master
        .mixed_carried
        .checked_add(2)
        .ok_or("P04 mixed count overflow")?;
    let mut readmission = TaskBoardPanel::default();
    for (reply, count, previous_count) in [
        (&master.carried, 1, None),
        (&master.depot_inbox[0], 1, Some(1)),
        (&master.depot_inbox[1], 0, Some(1)),
        (&master.availability, 2, None),
        (&master.mixed, mixed_count, Some(2)),
    ] {
        let mut available = assignments.clone();
        available
            .1
            .iter_mut()
            .find(|task| task.0 == master.available_item && task.2 == 0)
            .ok_or("P04 availability assignment must begin at zero")?
            .2 = count;
        let mut expected = active.clone();
        expected
            .weekly
            .deliveries
            .iter_mut()
            .find(|task| task.item == master.available_item)
            .ok_or("P04 active delivery assignment absent")?
            .current = count;
        if let Some(previous_count) = previous_count {
            let mut prior = available.clone();
            prior
                .1
                .iter_mut()
                .find(|task| task.0 == master.available_item)
                .ok_or("mixed refresh requires a populated delivery")?
                .2 = previous_count;
            verify_rendered_assignments(&panel_text(&readmission), &prior)?;
        } else {
            readmission = TaskBoardPanel {
                open: true,
                selected: true,
                ..TaskBoardPanel::default()
            };
        }
        let request = full_request(&mut readmission, FullIntent::Refresh)
            .ok_or("Master availability query request")?;
        verify_route(&request);
        assert_eq!(
            decode_request(&request.payload).map_err(|error| format!("{error:?}"))?,
            task_board::full::Request::query()
        );
        assert!(
            readmission.pending,
            "availability refresh must await its live result"
        );
        apply_full_result(&mut readmission, reply);
        assert!(
            !readmission.pending,
            "availability result must settle the refresh"
        );
        verify_master_panel(&readmission, &available)?;
        assert_eq!(readmission.weekly.as_ref(), Some(&expected));
        assert!(readmission.feedback.is_none());
        let text = panel_text(&readmission);
        assert!(
            !text
                .lines()
                .any(|line| line.starts_with("The server refused"))
        );
        verify_master_summary(&text, baseline.period)?;
        verify_master_experience(&text)?;
        verify_rendered_shop(&text, baseline)?;
        verify_rendered_assignments(&text, &available)?;
    }
    let slot = active
        .weekly
        .deliveries
        .iter()
        .position(|task| task.item == master.available_item)
        .ok_or("missing live delivery slot")?;
    let slot = u8::try_from(slot)?;
    let confirmation = WeeklyDeliveryConfirmation::open(&readmission, slot)
        .ok_or("eligible live delivery click did not open confirmation")?;
    assert_eq!(
        confirmation.prompt(),
        format!(
            "Do you really want to deliver {required}x item {}?",
            master.available_item
        )
    );
    assert!(!readmission.pending);
    let confirm = confirmation
        .confirm(&readmission)
        .ok_or("current delivery did not confirm")?;
    let command = full_request(&mut readmission, confirm).ok_or("confirmed delivery request")?;
    let request = decode_request(&command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!((request.action, request.selection), (6, u16::from(slot)));
    Ok(())
}

fn verify_master_renderings(
    started: &str,
    relog: &str,
    baseline: &Reply,
    assignments: &MasterAssignments,
) -> Result<(), Error> {
    for text in [started, relog] {
        verify_master_summary(text, baseline.period)?;
        verify_master_experience(text)?;
        verify_rendered_assignments(text, assignments)?;
        verify_rendered_shop(text, baseline)?;
    }
    assert_eq!(started, relog);
    Ok(())
}

#[test]
fn p04_master_rejects_identically_wrong_start_and_relog_renders() -> Result<(), Error> {
    let mut reply = task_board::full::decode_reply(&fixture()?.query.payload)
        .map_err(|error| format!("{error:?}"))?;
    reply.points = 0;
    reply.bounty_points = 0;
    reply.soulseals = 0;
    reply.weekly.started = true;
    reply.weekly.difficulty = 3;
    reply.weekly.kill_experience = 797603;
    reply.weekly.delivery_experience = 797603;
    let panel = TaskBoardPanel {
        weekly: Some(reply.clone()),
        ..TaskBoardPanel::default()
    };
    let text = panel_text(&panel);
    let assignments = (vec![], vec![]);
    verify_master_renderings(&text, &text, &reply, &assignments)?;
    for (before, after) in [
        ("multiplier 1", "multiplier 2"),
        ("week 2913", "week 2914"),
        ("started true", "started false"),
        ("difficulty 3", "difficulty 2"),
        ("expanded false", "expanded true"),
        ("Points: 0", "Points: 1"),
        ("Bounty points: 0", "Bounty points: 1"),
        ("Soulseals: 0", "Soulseals: 1"),
        ("Shop 24 —", "Shop 25 —"),
    ] {
        let wrong = text.replacen(before, after, 1);
        assert_ne!(wrong, text);
        assert!(verify_master_renderings(&wrong, &wrong, &reply, &assignments).is_err());
    }
    Ok(())
}

fn verify_unstarted_weekly(text: &str) -> Result<(), Error> {
    let expected = [
        "Weekly: started false, difficulty 0, expanded false, multiplier 1",
        "Kill XP: 0  Delivery XP: 0  Pending points: 0  Pending soulseals: 0",
    ];
    if !text
        .lines()
        .filter(|line| {
            line.starts_with("Weekly:")
                || line.starts_with("Kill ")
                || line.starts_with("Delivery ")
        })
        .eq(expected)
    {
        return Err("P04 level-399 rendered weekly state differs from the unstarted board".into());
    }
    Ok(())
}

#[test]
fn p04_unstarted_render_rejects_started_and_phantom_tasks() -> Result<(), Error> {
    let mut panel = TaskBoardPanel::default();
    apply_full_result(&mut panel, &fixture()?.query);
    let text = panel_text(&panel);
    verify_unstarted_weekly(&text)?;
    assert!(verify_unstarted_weekly(&text.replace("started false", "started true")).is_err());
    assert!(verify_unstarted_weekly(&format!("{text}\nKill 1. rat: 0/10")).is_err());
    Ok(())
}

fn verify_refusal_header(text: &str, expected: &str) -> Result<(), Error> {
    let heading = format!("Task Board — week {}", value(expected, "period")?);
    let balances = format!(
        "Points: {}  Bounty points: {}  Soulseals: {}",
        value(expected, "points")?,
        value(expected, "bounty_points")?,
        value(expected, "soulseals")?
    );
    let mut lines = text.lines();
    if lines.next() != Some(&heading) || lines.next() != Some(&balances) {
        return Err("Task Board heading or balances changed".into());
    }
    Ok(())
}

fn verify_replay(captured: Captured) -> Result<(), Error> {
    let e = captured.expected.as_str();
    let mut panel = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let query = full_request(&mut panel, FullIntent::Refresh).ok_or("query request")?;
    verify_route(&query);
    assert!(panel.pending);
    assert_eq!(
        decode_request(&query.payload).map_err(|e| format!("{e:?}"))?,
        task_board::full::Request::query()
    );
    apply_full_result(&mut panel, &captured.query);
    assert!(!panel.pending);
    assert_eq!(panel.feedback, None);

    let text = panel_text(&panel);
    verify_refusal_header(&text, e)?;
    let weekly = panel.weekly.clone().ok_or("weekly state")?;
    assert_eq!(weekly.weekly_results, None);
    assert_eq!(weekly.weekly.started.to_string(), value(e, "started")?);
    assert_eq!(weekly.weekly.kills.len().to_string(), value(e, "kills")?);
    assert_eq!(
        weekly.weekly.deliveries.len().to_string(),
        value(e, "deliveries")?
    );
    assert_eq!(weekly.shop.len().to_string(), value(e, "shop_count")?);
    verify_rendered_shop(&text, &weekly)?;
    verify_unstarted_weekly(&text)?;

    // StartWeekly above the character’s level is refused and the weekly state stays the same.
    assert!(weekly_start_click(&panel, Some(399), 3).is_none());
    assert!(!panel.pending);
    // The live refusal came from an adversarial wire request outside the disabled chooser.
    let start = full_request(&mut panel, FullIntent::StartWeekly(3)).ok_or("start request")?;
    verify_route(&start);
    let sent = decode_request(&start.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!((sent.action, sent.selection), (5, 3));
    apply_full_result(&mut panel, &captured.refused);
    assert!(!panel.pending);
    assert_eq!(
        panel.feedback,
        Some("The server refused: level too low for this difficulty")
    );
    let refused = panel.weekly.clone().ok_or("weekly state")?;
    assert_eq!(value(e, "refusal")?, "3");
    assert_eq!(refused.refusal.to_string(), value(e, "refusal")?);
    let mut unchanged = refused.clone();
    unchanged.refusal = 0;
    assert_eq!(unchanged, weekly);
    let refused_text = panel_text(&panel);
    verify_refusal_header(&refused_text, e)?;
    verify_unstarted_weekly(&refused_text)?;
    verify_rendered_shop(&refused_text, &weekly)?;
    assert!(refused_text.ends_with("The server refused: level too low for this difficulty"));

    let mut fresh = TaskBoardPanel {
        selected: true,
        ..TaskBoardPanel::default()
    };
    let readmission =
        full_request(&mut fresh, FullIntent::Refresh).ok_or("readmission query request")?;
    verify_route(&readmission);
    assert_eq!(
        decode_request(&readmission.payload).map_err(|e| format!("{e:?}"))?,
        task_board::full::Request::query()
    );
    apply_full_result(&mut fresh, &captured.readmission);
    assert!(!fresh.pending);
    assert_eq!(fresh.feedback, None);
    assert_eq!(fresh.weekly.as_ref(), Some(&weekly));
    let readmitted_text = panel_text(&fresh);
    verify_refusal_header(&readmitted_text, e)?;
    verify_unstarted_weekly(&readmitted_text)?;
    verify_rendered_shop(&readmitted_text, &weekly)?;

    if let Some(master) = captured.master {
        verify_master_replay(master, &weekly)?;
    }
    Ok(())
}

#[test]
fn p04_refusal_requires_the_rendered_shop() -> Result<(), Error> {
    let fixture = fixture()?;
    let mut panel = TaskBoardPanel::default();
    apply_full_result(&mut panel, &fixture.refused);
    let reply = panel.weekly.as_ref().ok_or("missing refusal board")?;
    let text = panel_text(&panel);
    verify_rendered_shop(&text, reply)?;
    verify_refusal_header(&text, &fixture.expected)?;
    for (original, altered) in [
        ("week ", "week 9"),
        ("Points: ", "Points: 9"),
        ("Bounty points: ", "Bounty points: 9"),
        ("Soulseals: ", "Soulseals: 9"),
    ] {
        assert!(
            verify_refusal_header(&text.replacen(original, altered, 1), &fixture.expected).is_err()
        );
    }
    let missing = text.replace("\nTask shop\n", "\n");
    verify_unstarted_weekly(&missing)?;
    assert!(missing.ends_with("The server refused: level too low for this difficulty"));
    assert!(verify_rendered_shop(&missing, reply).is_err());
    Ok(())
}

#[test]
fn p04_unit_projection_checks_rendering_and_invalid_results() -> Result<(), Error> {
    verify_replay(fixture()?)?;
    let mut panel = TaskBoardPanel {
        selected: true,
        ..TaskBoardPanel::default()
    };
    full_request(&mut panel, FullIntent::StartWeekly(3)).ok_or("start request")?;
    apply_full_result(&mut panel, &fixture()?.refused);
    let refused = panel.weekly.clone().ok_or("weekly state")?;
    assert_invalid_results(&mut panel, &refused)
}

#[test]
fn p04_master_panels_reject_pending_and_corrupted_assignments() -> Result<(), Error> {
    let mut reply = task_board::full::decode_reply(&fixture()?.query.payload)
        .map_err(|error| format!("{error:?}"))?;
    reply.weekly.kills.push(task_board::full::KillTask {
        race: "oteryn:creature.demon".into(),
        required: 300,
        current: 0,
    });
    reply
        .weekly
        .deliveries
        .push(task_board::full::DeliveryTask {
            item: 813,
            required: 100,
            current: 0,
            delivered: false,
        });
    let committed = (
        vec![("oteryn:creature.demon".into(), 300, 0)],
        vec![(813, 100, 0, false)],
    );
    let mut panel = TaskBoardPanel {
        weekly: Some(reply.clone()),
        ..TaskBoardPanel::default()
    };
    verify_master_panel(&panel, &committed)?;
    panel.pending = true;
    assert!(verify_master_panel(&panel, &committed).is_err());
    panel.pending = false;
    for mutate in [
        (|reply: &mut Reply| reply.weekly.kills[0].required += 1) as fn(&mut Reply),
        |reply| reply.weekly.deliveries[0].item += 1,
        |reply| reply.weekly.deliveries[0].required += 1,
    ] {
        let mut corrupted = reply.clone();
        mutate(&mut corrupted);
        panel.weekly = Some(corrupted);
        assert!(verify_master_panel(&panel, &committed).is_err());
    }
    let mut available = committed.clone();
    available.1[0].2 = 1;
    reply.weekly.started = true;
    panel.weekly = Some(reply.clone());
    assert!(verify_master_panel(&panel, &available).is_err());
    assert!(verify_rendered_assignments(&panel_text(&panel), &available).is_err());
    reply.weekly.deliveries[0].current = 1;
    panel.weekly = Some(reply);
    verify_master_panel(&panel, &available)?;
    verify_rendered_assignments(&panel_text(&panel), &available)?;
    Ok(())
}

#[test]
fn p04_master_xp_rejects_identically_wrong_or_missing_rendering() -> Result<(), Error> {
    let expected = "Kill XP: 797603  Delivery XP: 797603  Pending points: 0  Pending soulseals: 0";
    verify_master_experience(expected)?;
    for wrong in [
        "".to_owned(),
        expected.replacen("797603", "797602", 1),
        expected.replace("797603", "797602"),
    ] {
        assert!(verify_master_experience(&wrong).is_err());
    }
    Ok(())
}

#[test]
fn p04_master_text_rejects_consistent_omission_and_misrendering() -> Result<(), Error> {
    let assignments = (
        vec![("oteryn:creature.demon".into(), 300, 0)],
        vec![(813, 100, 0, false)],
    );
    let expected = "Kill 1. demon: 0/300\nDelivery 1. 813: 0/100  delivered: false";
    verify_rendered_assignments(expected, &assignments)?;
    assert!(verify_rendered_assignments("Kill 1. demon: 0/300", &assignments).is_err());
    assert!(verify_rendered_assignments(&expected.replace("0/100", "0/99"), &assignments).is_err());
    Ok(())
}

#[test]
fn p04_mixed_refresh_rejects_the_preceding_stash_only_render() -> Result<(), Error> {
    let assignments = (vec![], vec![(813, 10, 12, false)]);
    let refreshed = "Delivery 1. 813: 12/10  delivered: false";
    verify_rendered_assignments(refreshed, &assignments)?;
    let stale = refreshed.replace("12/10", "2/10");
    assert!(verify_rendered_assignments(&stale, &assignments).is_err());
    Ok(())
}

#[test]
fn task_board_shop_labels_use_global_names() -> Result<(), Error> {
    for (offer, name) in shop_oracle()? {
        assert_eq!(
            shop_offer_choice(&offer, u64::from(offer.price)),
            format!(
                "{}. {name} — {} task points — Available",
                offer.index + 1,
                offer.price
            )
        );
    }
    Ok(())
}

#[test]
fn p04_shop_oracle_rejects_omitted_or_reordered_rendered_offers() -> Result<(), Error> {
    let mut panel = TaskBoardPanel {
        selected: true,
        ..TaskBoardPanel::default()
    };
    full_request(&mut panel, FullIntent::Refresh).ok_or("query request")?;
    apply_full_result(&mut panel, &fixture()?.query);
    let board = panel.weekly.as_ref().ok_or("query board")?;
    let rendered = panel_text(&panel);
    verify_rendered_shop(&rendered, board)?;
    let missing = rendered
        .lines()
        .filter(|line| !line.starts_with("Shop 24 — "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(verify_rendered_shop(&missing, board).is_err());
    assert!(verify_rendered_shop(&rendered.replace("Shop 2 —", "Shop 3 —"), board).is_err());
    Ok(())
}

#[test]
fn p04_envelope_parser_requires_exact_binding_and_shape() -> Result<(), Error> {
    let session = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
    let wire = oteryn_protocol_oteryn::encode_command_result(
        1,
        12,
        7,
        CommandStatus::Rejected,
        &[0, 255],
    )?;
    let mut envelope = serde_json::json!({
        "game_session_id": session,
        "wire": wire,
    });
    let bytes = serde_json::to_vec(&envelope)?;
    let parsed = parse_live_result(&bytes, session, 7, 12)?;
    assert_eq!(parsed.status, CommandStatus::Rejected);
    assert_eq!(parsed.payload, [0, 255]);
    assert!(parse_live_result(&bytes, session, 8, 12).is_err());
    assert!(parse_live_result(&bytes, session, 7, 11).is_err());
    assert!(parse_live_result(&bytes, "wrong session", 7, 12).is_err());
    envelope["extra"] = serde_json::Value::Null;
    assert!(parse_live_result(&serde_json::to_vec(&envelope)?, session, 7, 12).is_err());
    Ok(())
}

fn assert_invalid_results(panel: &mut TaskBoardPanel, refused: &Reply) -> Result<(), Error> {
    // Undecodable and rejected replies leave the confirmed board untouched.
    full_request(panel, FullIntent::Refresh).ok_or("query request")?;
    apply_full_result(panel, &result(CommandStatus::Accepted, &[0xff, 0x00]));
    assert_eq!(
        panel.feedback,
        Some("The server returned an invalid Task Board reply")
    );
    assert_eq!(panel.weekly.as_ref(), Some(refused));
    full_request(panel, FullIntent::Refresh).ok_or("query request")?;
    apply_full_result(panel, &result(CommandStatus::Rejected, &[]));
    assert_eq!(
        panel.feedback,
        Some("The server refused the Task Board action")
    );
    assert_eq!(panel.weekly.as_ref(), Some(refused));
    Ok(())
}

#[test]
fn p04_delivery_click_requires_confirmation_and_rejects_a_changed_assignment() -> Result<(), Error>
{
    let mut panel = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let mut reply = task_board::full::decode_reply(&fixture()?.query.payload)
        .map_err(|error| format!("{error:?}"))?;
    reply.weekly.started = true;
    reply
        .weekly
        .deliveries
        .push(task_board::full::DeliveryTask {
            item: 813,
            required: 72,
            current: 102,
            delivered: false,
        });
    super::apply_weekly(&mut panel, reply);
    let display = WeeklyDeliveryConfirmation::open(&panel, 0).ok_or("confirmation must open")?;
    assert_eq!(
        display.prompt(),
        "Do you really want to deliver 72x item 813?"
    );
    assert!(!panel.pending);
    assert_eq!(display.confirm(&panel), Some(FullIntent::Deliver(0)));
    let board = panel.weekly.as_mut().ok_or("board")?;
    board.weekly.deliveries[0].required = 73;
    assert!(display.confirm(&panel).is_none());
    Ok(())
}

#[test]
fn p04_delivery_click_requires_confirmation_and_rejects_a_changed_assignment() -> Result<(), Error>
{
    let mut panel = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let mut reply =
        task_board::full::decode_reply(&fixture()?.query).map_err(|error| format!("{error:?}"))?;
    reply.weekly.started = true;
    reply
        .weekly
        .deliveries
        .push(task_board::full::DeliveryTask {
            item: 813,
            required: 72,
            current: 102,
            delivered: false,
        });
    super::apply_weekly(&mut panel, reply);
    let display = WeeklyDeliveryConfirmation::open(&panel, 0).ok_or("confirmation must open")?;
    assert_eq!(
        display.prompt(),
        "Do you really want to deliver 72x item 813?"
    );
    assert!(!panel.pending);
    assert_eq!(display.confirm(&panel), Some(FullIntent::Deliver(0)));
    let board = panel.weekly.as_mut().ok_or("board")?;
    board.weekly.deliveries[0].required = 73;
    assert!(display.confirm(&panel).is_none());
    Ok(())
}

#[test]
fn p04_master_start_click_requires_level_four_hundred() -> Result<(), Error> {
    let mut panel = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let reply =
        task_board::full::decode_reply(&fixture()?.query).map_err(|error| format!("{error:?}"))?;
    super::apply_weekly(&mut panel, reply);
    assert!(weekly_start_click(&panel, Some(399), 3).is_none());
    assert!(weekly_start_click(&panel, None, 3).is_none());
    assert_eq!(
        weekly_start_click(&panel, Some(400), 3),
        Some(FullIntent::StartWeekly(3))
    );
    assert_eq!(
        weekly_start_click(&panel, Some(8), 0),
        Some(FullIntent::StartWeekly(0))
    );
    assert!(weekly_start_click(&panel, Some(400), 4).is_none());
    Ok(())
}
