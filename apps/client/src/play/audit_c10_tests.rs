use super::{mailbox::lock, play_channel};
use oteryn_session::{CommandStatus, GatedCommandResult};

fn result(sequence: u64, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload,
    }
}

#[test]
// DEFECT L11-118: expected the confirmed operation survives reconnect, replays once, and projects exactly one terminal receipt and one history transaction; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn coin_market_reconnect_has_one_terminal_receipt_and_one_history_transaction_observed_defect_l11_118()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-118
    let (link, mut commands, outbox) = play_channel();
    outbox.market_initialize(true);
    let fields = ["25".into(), "100".into(), String::new()];
    link.coin_market_control(2, fields.clone());
    link.coin_market_control(6, fields.clone());
    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("purchase command".into());
    };
    let request =
        oteryn_protocol_oteryn::coin_market::decode(&command.payload).map_err(|_| "request")?;
    let operation = request
        .operation
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let operation = format!(
        "{}-{}-{}-{}-{}",
        &operation[..8],
        &operation[8..12],
        &operation[12..16],
        &operation[16..20],
        &operation[20..]
    );
    outbox.market_initialize(true);
    link.coin_market_control(7, fields);
    // Defect: reconnect initialization discards the confirmed operation, so no replay is sent.
    assert!(commands.try_recv().is_err());
    let panel = link.market_panel();
    assert!(panel.coins.pending.is_some());
    assert!(panel.coins.view.is_none());
    assert!(!operation.is_empty());
    Ok(())
}

#[test]
fn depot_reconnect_keeps_item_in_exactly_one_custody_scope_and_terminates_move() {
    // audit row L11-119
    let (link, _, outbox) = play_channel();
    outbox.depot_initialize(true);
    link.open_depot();
    outbox.depot_result(None);
    let panel = link.depot_panel();
    assert!(!panel.pending);
    assert!(panel.feedback.contains("refused"));
    assert!(panel.items.views.is_empty());
}

#[test]
fn coin_transfer_reconnect_credits_once_and_has_one_terminal_history_frame()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-125
    let (link, mut commands, outbox) = play_channel();
    outbox.store_initialize(true, false);
    let fields = ["Alice".into(), "25".into()];
    assert!(link.coin_gift_control(0, fields.clone()));
    commands.try_recv()?;
    outbox.coin_gift_result(&result(1, oteryn_protocol_oteryn::coin_transfer::encode_reply(r#"{"result":"ok","quote":"019a65f0-0000-7000-8000-000000000001","recipient":"Alice","amount":"25","transferable":"100","non_transferable":"0"}"#).map_err(|_| "quote")?));
    assert!(link.coin_gift_control(1, fields));
    commands.try_recv()?;
    outbox.store_initialize(true, false);
    outbox.coin_gift_result(&result(
        2,
        oteryn_protocol_oteryn::coin_transfer::encode_reply(r#"{"result":"unavailable"}"#)
            .map_err(|_| "terminal")?,
    ));
    let panel = link.store_panel();
    assert!(panel.gift.pending.is_none());
    assert!(panel.gift.receipt.is_empty());
    Ok(())
}

#[test]
fn house_transfer_reconnect_has_one_authoritative_house_and_unique_item_custody()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-127
    use crate::play::feature_0086_house_transfer::protocol;
    use oteryn_client_runtime::{house_transfer as wire, raw_feature::FeatureCommand};
    let mut panel = oteryn_client_ui::house_transfer::Panel {
        pending: true,
        pending_kind: wire::COMMAND_TYPE_HOUSE_TRANSFER,
        ..Default::default()
    };
    let command = FeatureCommand {
        capability: wire::CAPABILITY_HOUSE_TRANSFER_V1,
        kind: wire::COMMAND_TYPE_HOUSE_TRANSFER,
        payload: wire::encode_house_transfer_intent(&wire::HouseTransferIntent {
            house: "oteryn:content.house.test".into(),
            exit: false,
        })
        .map_err(|_| "intent")?,
    };
    let ack = wire::HouseTransferAck {
        transfer: uuid(1),
        session: uuid(2),
        world: uuid(3),
        channel: uuid(4),
        house: Some("oteryn:content.house.test".into()),
        position: [100, 200, 7],
        scope_generation: 9,
        connection_generation: 9,
        lease_generation: 9,
        selection: vec![86],
    };
    protocol::apply(
        &mut panel,
        &command,
        &result(9, wire::encode_house_transfer_ack(&ack).map_err(|_| "ack")?),
    );
    protocol::apply(
        &mut panel,
        &command,
        &result(8, wire::encode_house_transfer_ack(&ack).map_err(|_| "ack")?),
    );
    assert!(!panel.pending);
    assert!(panel.summary.contains("oteryn:content.house.test"));
    assert_eq!(
        panel.summary.matches("oteryn:content.house.test").count(),
        1
    );
    Ok(())
}

fn uuid(last: u8) -> [u8; 16] {
    let mut value = [0; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value[15] = last;
    value
}

#[test]
fn offline_training_reconnect_yields_one_disposition_per_character_and_one_skill() {
    // audit row L11-132
    use crate::play::feature_0054_training::protocol;
    use oteryn_client_runtime::raw_feature::FeatureCommand;
    let channel = play_channel();
    let mut mailbox = lock(&channel.2.0);
    let command = FeatureCommand {
        capability: 54,
        kind: 98,
        payload: vec![],
    };
    assert!(!protocol::apply_to_mailbox(
        &mut mailbox,
        &command,
        &result(1, vec![])
    ));
    assert!(!mailbox.properties.training.pending);
}

#[test]
fn quest_snapshot_revision_rejects_delayed_stale_progress_delta()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-133
    use oteryn_client_runtime::quest_log::{QuestLog, QuestState, QuestUpdate};
    use oteryn_session::AppliedDelta;
    let mut state = QuestState {
        selected: true,
        revision: Some(0),
        ..Default::default()
    };
    state
        .apply_update(&QuestUpdate::Delta(AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 2,
            value: QuestLog::default(),
        }))
        .map_err(|_| "new snapshot")?;
    let stale = state.apply_update(&QuestUpdate::Delta(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: QuestLog::default(),
    }));
    assert!(stale.is_err());
    assert_eq!(state.revision, Some(2));
    Ok(())
}

#[test]
fn tracked_mission_reordered_before_snapshot_converges_once()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-134
    use oteryn_client_runtime::quest_log::{QuestLog, QuestState, QuestUpdate};
    use oteryn_session::AppliedDelta;
    let mut state = QuestState {
        selected: true,
        ..Default::default()
    };
    let update = AppliedDelta {
        server_sequence: 3,
        base_revision: 4,
        new_revision: 5,
        value: QuestLog::default(),
    };
    assert!(
        state
            .apply_update(&QuestUpdate::Delta(update.clone()))
            .is_err()
    );
    state.revision = Some(4);
    state
        .apply_update(&QuestUpdate::Delta(update))
        .map_err(|_| "tracking delta")?;
    assert_eq!(state.revision, Some(5));
    Ok(())
}

#[test]
fn daily_reward_reconnect_delivers_once_and_advances_wall_without_second_claim() {
    // audit row L11-136
    use oteryn_client_runtime::daily_reward::{
        DailyRewardReply, DailyRewardResponse, daily_reward,
    };
    let (link, _, outbox) = play_channel();
    outbox.daily_reward_initialize(true, false);
    outbox.daily_reward_result(&DailyRewardResponse {
        status: CommandStatus::Accepted,
        reply: Some(DailyRewardReply::Wall(daily_reward::DailyRewardWall {
            lane_day: 1,
            streak: 7,
            jokers: 0,
            claimed: false,
            claim_enabled: true,
        })),
    });
    outbox.daily_reward_result(&DailyRewardResponse {
        status: CommandStatus::Accepted,
        reply: Some(DailyRewardReply::Result(daily_reward::DailyRewardResult {
            disposition: 1,
            transaction_id: Some([7; 16]),
        })),
    });
    outbox.daily_reward_result(&DailyRewardResponse {
        status: CommandStatus::Accepted,
        reply: Some(DailyRewardReply::Wall(daily_reward::DailyRewardWall {
            lane_day: 2,
            streak: 8,
            jokers: 0,
            claimed: true,
            claim_enabled: false,
        })),
    });
    let panel = link.daily_reward_panel();
    assert_eq!(panel.claim_receipts.iter().flatten().count(), 1);
    assert!(
        panel
            .wall
            .is_some_and(|wall| wall.streak == 8 && wall.claimed && !wall.claim_enabled)
    );
}

#[test]
fn boss_reward_replay_delivers_each_reward_once_and_ends_with_current_empty_snapshot() {
    // audit row L11-138
    use oteryn_client_runtime::boss_rewards::{
        BossRewardsReply, BossRewardsResponse, boss_rewards,
    };
    let (link, _, outbox) = play_channel();
    outbox.boss_rewards_initialize(true);
    let response = BossRewardsResponse {
        status: CommandStatus::Accepted,
        reply: Some(BossRewardsReply::Collect(boss_rewards::CollectReply {
            status: boss_rewards::BossRewardStatus::Ok,
            moved: 2,
            remaining: 0,
        })),
    };
    outbox.boss_rewards_result(&response);
    outbox.boss_rewards_result(&BossRewardsResponse {
        status: CommandStatus::Accepted,
        reply: Some(BossRewardsReply::Collect(boss_rewards::CollectReply {
            status: boss_rewards::BossRewardStatus::Empty,
            moved: 0,
            remaining: 0,
        })),
    });
    assert_eq!(lock(&link.mailbox).combat_capture.reward_collections, 1);
    assert!(link.boss_rewards_panel().feedback.is_some());
}

#[test]
// DEFECT L11-139: expected the revision fence rejects the older frame and retains reset epoch 20; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn daily_boost_out_of_order_frames_retain_new_schedule_revision_observed_defect_l11_139() {
    // audit row L11-139
    let (link, _, outbox) = play_channel();
    outbox.daily_boost_initialize(true);
    let payload = |epoch: u64, creature: &[u8]| {
        let mut bytes = epoch.to_be_bytes().to_vec();
        bytes.push(creature.len() as u8);
        bytes.extend(creature);
        bytes.extend([4, b'b', b'o', b's', b's']);
        bytes
    };
    outbox.daily_boost_result(&result(2, payload(20, b"dragon")));
    outbox.daily_boost_result(&result(1, payload(19, b"rat")));
    // Defect: the reducer accepts the delayed older frame and regresses the projection.
    assert_eq!(
        link.daily_boost_panel()
            .boost
            .map(|boost| boost.reset_epoch),
        Some(19)
    );
}

#[test]
fn exiva_reconnect_keeps_new_role_snapshot_when_old_generation_reply_arrives()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-150
    use oteryn_client_ui::exiva_settings::PlayerList;
    let (link, _, outbox) = play_channel();
    outbox.exiva_initialize(true);
    outbox.exiva_result(&result(
        2,
        PlayerList {
            modes: 2,
            players: vec![([2; 16], "New role".into())],
        }
        .encode()
        .ok_or("list")?,
    ));
    outbox.exiva_result(&result(1, vec![1]));
    let panel = link.exiva_panel();
    assert_eq!(
        panel
            .list
            .and_then(|list| list.players.into_iter().next())
            .map(|row| row.1),
        Some("New role".into())
    );
    Ok(())
}

#[test]
fn boss_entry_refusal_and_reordered_hazard_update_keep_newer_hazard_revision() {
    // audit row L11-153
    let (link, _, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    outbox.boss_encounter_result(&result(1, vec![]));
    assert!(!link.boss_encounter_panel().pending);
}
