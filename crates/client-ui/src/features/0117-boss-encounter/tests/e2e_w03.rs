//! W03 replay: the personal reward chest (BOSS_REWARD_OPEN) applied by the production client
//! reducer `apply_result` (`protocol.rs`, chest summary in `protocol/auxiliary.rs`), then the
//! BROWSE refusal and the out-of-reach COLLECT_ALL applied by `boss_rewards::apply_result`
//! (`crates/client-ui/src/features/0224-boss-rewards/protocol.rs`).
use super::*;
use crate::boss_rewards::{
    BossRewardsCommand, BossRewardsPanel, BossRewardsReply, BossRewardsResponse,
    Intent as RewardIntent, boss_rewards as rewards_wire,
};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use sha2::{Digest, Sha256};

type Error = Box<dyn std::error::Error>;

fn exchange(
    root: &std::path::Path,
    binding: &str,
    name: &str,
    kind: u32,
    status: CommandStatus,
) -> Result<(Vec<u8>, GatedCommandResult), Error> {
    use oteryn_protocol_oteryn::{
        Direction, MessageType, decode_command_result, decode_wire_envelope,
    };

    let read = |side| -> Result<Vec<u8>, Error> {
        let bytes = std::fs::read(root.join(format!("w03-{name}-{side}.bin")))?;
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(digest, value(binding, &format!("{name}_{side}_sha256"))?);
        Ok(bytes)
    };
    let raw_request = read("request")?;
    let request_envelope = decode_wire_envelope(&raw_request)?;
    request_envelope.validate(Direction::ClientToServer, true)?;
    let generation = request_envelope.connection_generation();
    let request = request_envelope.client_command(generation)?;
    assert_eq!(request.command_type, kind);

    let raw_reply = read("reply")?;
    let reply_envelope = decode_wire_envelope(&raw_reply)?;
    reply_envelope.validate(Direction::ServerToClient, true)?;
    assert_eq!(reply_envelope.message_type(), MessageType::CommandResult);
    assert_eq!(reply_envelope.connection_generation(), generation);
    let reply = decode_command_result(reply_envelope.payload())?;
    let sequence = reply_envelope.server_sequence();
    assert_eq!(reply.command_id, request.command_id);
    assert_eq!(reply.status, status);
    assert_eq!(
        value(binding, name)?,
        format!("{}|{sequence}", reply.command_id)
    );
    Ok((
        request.payload.to_vec(),
        GatedCommandResult {
            command_id: reply.command_id,
            server_sequence: sequence,
            status: reply.status,
            payload: reply.payload.to_vec(),
        },
    ))
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected line {key} absent").into())
}

fn hex_id(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
#[ignore = "requires a fresh live node capture"]
fn e2e_w03_replays_reward_chest_browse_refusal_and_collect_refusal() -> Result<(), Error> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live W03 capture")?;
    let root = std::path::Path::new(&root);
    let binding = std::fs::read_to_string(root.join("w03-expected.txt"))?;
    let expected = binding.as_str();
    assert_eq!(
        std::env::var("W03_CAPTURE_BINDING")?,
        expected.replace('\n', ";")
    );
    let (open_wire, open_frame) = exchange(root, expected, "open", 340, CommandStatus::Accepted)?;
    let (rejected_wire, rejected_frame) = exchange(
        root,
        expected,
        "rejected_open",
        340,
        CommandStatus::Rejected,
    )?;
    let (browse_wire, browse_frame) =
        exchange(root, expected, "browse", 428, CommandStatus::Accepted)?;
    let (collect_wire, collect_frame) =
        exchange(root, expected, "collect", 430, CommandStatus::Accepted)?;
    let (known_wire, known_frame) =
        exchange(root, expected, "known_browse", 428, CommandStatus::Accepted)?;
    let (reachable_wire, reachable_frame) = exchange(
        root,
        expected,
        "reachable_collect",
        430,
        CommandStatus::Accepted,
    )?;
    assert_eq!(rejected_wire, [0xff]);
    assert!(rejected_frame.payload.is_empty());
    for (first, next) in [
        (&open_frame, &rejected_frame),
        (&rejected_frame, &collect_frame),
        (&collect_frame, &known_frame),
        (&known_frame, &browse_frame),
    ] {
        assert!(first.command_id < next.command_id && first.server_sequence < next.server_sequence);
    }
    let mut panel = BossEncounterPanel {
        selected: true,
        ..BossEncounterPanel::default()
    };
    let open = request(&mut panel, Intent::Rewards).ok_or("reward open request")?;
    assert_eq!((open.capability, open.kind), (117, 340));
    assert!(open.payload.is_empty());
    assert_eq!(open.payload, open_wire);
    assert!(apply_result(&mut panel, &open_frame));
    let groups: usize = value(expected, "groups")?.parse()?;
    assert!(
        groups > 0,
        "an empty reward response does not exercise the chest display"
    );
    assert!(panel.rewards.as_ref().is_some_and(|chest| {
        chest
            .entries
            .iter()
            .any(|entry| entry.boss_key == "oteryn:boss.faceless_bane" && entry.item_count > 0)
    }));
    let mut text = format!(
        "Reward groups: {groups} | Server time: {}\r\n",
        value(expected, "now")?
    );
    for index in 0..groups {
        let fields: Vec<&str> = value(expected, &format!("group{index}"))?
            .split('|')
            .collect();
        let [boss, death, items, expires] = fields.as_slice() else {
            return Err("group line malformed".into());
        };
        text.push_str(&format!(
            "{boss} | Death: {death} | Items: {items} | Expires: {expires}\n"
        ));
    }
    text.push_str("Use Boss rewards (Ctrl+Shift+1) with a death id to collect.");
    assert_eq!(panel.summary, text);
    assert_eq!(
        panel.rewards.as_ref().map(|chest| chest.entries.len()),
        Some(groups)
    );

    // A rejected OPEN keeps the chest and summary the server last confirmed.
    let (summary, chest) = (panel.summary.clone(), panel.rewards.clone());
    request(&mut panel, Intent::Rewards).ok_or("second open")?;
    assert!(!apply_result(&mut panel, &rejected_frame));
    assert_eq!(panel.summary, summary);
    assert_eq!(panel.rewards, chest);
    assert!(!panel.pending);
    assert_eq!(
        panel.feedback,
        Some("The server refused the boss status query")
    );

    let earned_death = panel
        .rewards
        .as_ref()
        .and_then(|chest| {
            chest.entries.iter().find(|entry| {
                entry.boss_key == "oteryn:boss.faceless_bane"
                    && hex_id(&entry.death) == value(expected, "earned_death").unwrap_or_default()
            })
        })
        .ok_or("live OPEN omitted the earned death")?
        .death;
    let mut earned_panel = BossRewardsPanel {
        selected: true,
        death: earned_death,
        ..BossRewardsPanel::default()
    };
    let Some(BossRewardsCommand::Browse(request)) =
        crate::boss_rewards::request(&mut earned_panel, RewardIntent::Browse)
    else {
        return Err("earned BROWSE request missing".into());
    };
    assert_eq!(
        rewards_wire::encode_browse_request(&request).map_err(|e| format!("{e:?}"))?,
        known_wire
    );
    let known = rewards_wire::decode_browse_reply(&known_frame.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(known.status, rewards_wire::BossRewardStatus::Ok);
    assert_eq!(known.death, earned_death);
    let expiry: u64 = value(expected, "earned_expiry")?.parse()?;
    assert_eq!(known.expires_at_unix_ms, expiry);
    assert!(!known.more);
    let item_count: usize = value(expected, "earned_rows")?.parse()?;
    assert!(item_count > 0);
    assert_eq!(known.rows.len(), item_count);
    let mut rendered = format!(
        "Boss rewards\nDeath: {}\nExpires: {expiry}\n",
        hex_id(&earned_death)
    );
    for (index, row) in known.rows.iter().enumerate() {
        let item = value(expected, &format!("item{index}"))?;
        assert_eq!(
            format!(
                "{}|{}|{}",
                row.ordinal, row.definition_reference, row.quantity
            ),
            item
        );
        let parts: Vec<_> = item.split('|').collect();
        let [ordinal, definition, quantity] = parts.as_slice() else {
            return Err("invalid captured reward item".into());
        };
        rendered.push_str(&format!("#{ordinal}: item {definition} x{quantity}\n"));
    }
    assert!(crate::boss_rewards::apply_result(
        &mut earned_panel,
        &BossRewardsResponse {
            status: known_frame.status,
            reply: Some(BossRewardsReply::Browse(known)),
        }
    ));
    assert_eq!(crate::boss_rewards::panel_text(&earned_panel), rendered);

    // An unknown death produces a typed empty page.
    let mut rewards = BossRewardsPanel {
        selected: true,
        death: [0x57; 16],
        ..BossRewardsPanel::default()
    };
    let browse_request = crate::boss_rewards::request(&mut rewards, RewardIntent::Browse)
        .ok_or("reward BROWSE request refused")?;
    let BossRewardsCommand::Browse(request) = browse_request else {
        return Err("wrong BROWSE command".into());
    };
    assert_eq!((request.death, request.after_ordinal), ([0x57; 16], 0));
    assert_eq!(
        rewards_wire::encode_browse_request(&request).map_err(|e| format!("{e:?}"))?,
        browse_wire
    );
    let browse = rewards_wire::decode_browse_reply(&browse_frame.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(browse.death, [0x57; 16]);
    assert_eq!(browse.expires_at_unix_ms, 0);
    assert!(!browse.more);
    assert!(browse.rows.is_empty());
    assert_eq!(
        format!("{:?}", browse.status),
        value(expected, "browse_status")?
    );
    assert!(!crate::boss_rewards::apply_result(
        &mut rewards,
        &BossRewardsResponse {
            status: browse_frame.status,
            reply: Some(BossRewardsReply::Browse(browse)),
        }
    ));
    assert_eq!(value(expected, "browse_status")?, "Empty");
    assert_eq!(rewards.feedback, Some("No live rewards remain"));
    assert!(rewards.browse.as_ref().is_some_and(|b| b.rows.is_empty()));

    // COLLECT_ALL away from a chest moves nothing and names the refusal.
    let collect_request = crate::boss_rewards::request(&mut rewards, RewardIntent::CollectAll)
        .ok_or("reward COLLECT_ALL request refused")?;
    let BossRewardsCommand::CollectAll(request) = collect_request else {
        return Err("wrong COLLECT_ALL command".into());
    };
    assert!(request.death.is_none());
    assert_eq!(
        rewards_wire::encode_collect_all_request(&request).map_err(|e| format!("{e:?}"))?,
        collect_wire
    );
    let collect = rewards_wire::decode_collect_reply(&collect_frame.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        format!("{:?}", collect.status),
        value(expected, "collect_status")?
    );
    assert_eq!(collect.moved.to_string(), value(expected, "collect_moved")?);
    assert_eq!(
        collect.remaining.to_string(),
        value(expected, "collect_remaining")?
    );
    assert!(!crate::boss_rewards::apply_result(
        &mut rewards,
        &BossRewardsResponse {
            status: collect_frame.status,
            reply: Some(BossRewardsReply::Collect(collect)),
        }
    ));
    {
        assert_eq!(value(expected, "collect_status")?, "OutOfReach");
        assert_eq!(value(expected, "collect_moved")?, "0");
        assert_eq!(value(expected, "collect_remaining")?, "0");
    }
    assert_eq!(
        rewards.feedback,
        Some("Move next to a qualified reward chest")
    );
    assert_eq!(
        crate::boss_rewards::panel_text(&rewards),
        "Boss rewards\nEnter the server death id, then browse\nMove next to a qualified reward chest\n",
    );

    let Some(BossRewardsCommand::CollectAll(request)) =
        crate::boss_rewards::request(&mut earned_panel, RewardIntent::CollectAll)
    else {
        return Err("reachable COLLECT_ALL request missing".into());
    };
    assert_eq!(
        rewards_wire::encode_collect_all_request(&request).map_err(|e| format!("{e:?}"))?,
        reachable_wire
    );
    let reachable = rewards_wire::decode_collect_reply(&reachable_frame.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(reachable.status, rewards_wire::BossRewardStatus::Ok);
    assert_eq!(usize::from(reachable.moved), item_count);
    assert_eq!(reachable.remaining, 0);
    assert!(crate::boss_rewards::apply_result(
        &mut earned_panel,
        &BossRewardsResponse {
            status: reachable_frame.status,
            reply: Some(BossRewardsReply::Collect(reachable)),
        }
    ));
    assert!(earned_panel.browse.is_none());
    assert_eq!(
        crate::boss_rewards::panel_text(&earned_panel),
        "Boss rewards\nEnter the server death id, then browse\n"
    );
    Ok(())
}
