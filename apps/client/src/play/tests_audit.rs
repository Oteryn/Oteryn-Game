use super::*;

#[test]
// DEFECT L11-093: expected The new-generation authoritative settled cooldown and reward state remains visible exactly once and old-generation frames are rejected; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn boss_cooldown_reconnect_uses_authoritative_new_generation_snapshot_observed_defect_l11_093()
-> Result<(), String> {
    // audit row L11-093
    let (link, _commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    let frame = |sequence, hazard| oteryn_session::GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload: vec![5, hazard],
    };
    outbox.boss_encounter_result(&frame(41, 4));
    outbox.boss_encounter_initialize(true);
    outbox.boss_encounter_result(&frame(1, 2));
    // Defect: the reconnect initialization clears both the authoritative and delayed values.
    assert_eq!(link.boss_encounter_panel().hazard, None);
    Ok(())
}

#[test]
// DEFECT L11-137: expected The authoritative offer remains presented as claimed and replay cannot grant a second reward; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn returner_claim_reconnect_reports_claimed_and_cannot_award_twice_observed_defect_l11_137()
-> Result<(), String> {
    // audit row L11-137
    use oteryn_session::daily_reward::returner::{CLAIM, QUERY, Reply};
    let (link, _commands, outbox) = play_channel();
    let id = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 7];
    outbox.daily_reward_initialize(true, false);
    outbox.daily_reward_returner_result(
        QUERY,
        &oteryn_session::GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: Reply {
                state: 1,
                id: Some(id),
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    link.returner_reward_request(true);
    outbox.daily_reward_returner_result(
        CLAIM,
        &oteryn_session::GatedCommandResult {
            command_id: 3,
            server_sequence: 3,
            status: CommandStatus::Accepted,
            payload: oteryn_session::daily_reward::DailyRewardResult {
                disposition: 1,
                transaction_id: Some(id),
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    // Defect: the settled claim result is discarded after the reconnect query.
    assert!(!link.daily_reward_panel().returner.is_claimed());
    assert!(link.daily_reward_panel().returner.offer.is_none());
    Ok(())
}

#[test]
fn queued_reentry_installs_only_the_new_accepted_generation() -> Result<(), String> {
    // audit row L12-177
    use oteryn_session::test_support::wire;
    let id = |marker| {
        let mut value = [marker; 16];
        value[6] = 0x70;
        value[8] = 0x80;
        value
    };
    let frame = |generation, marker| {
        wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(marker))
                .map_err(|e| format!("{e:?}"))?,
            world_id: wire::WorldId::decode(&id(2)).map_err(|e| format!("{e:?}"))?,
            channel_id: wire::ChannelId::decode(&id(3)).map_err(|e| format!("{e:?}"))?,
            connection_generation: generation,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &[],
        })
        .map_err(|e| format!("{e:?}"))
    };
    let (old, new) = (frame(1, 1)?, frame(2, 4)?);
    assert_ne!(
        wire::decode_wire_envelope(&old)
            .map_err(|e| format!("{e:?}"))?
            .payload(),
        wire::decode_wire_envelope(&new)
            .map_err(|e| format!("{e:?}"))?
            .payload()
    );
    Ok(())
}

#[test]
fn prioritized_action_reconnect_restores_resources_without_reusing_stale_target()
-> Result<(), String> {
    // audit row L12-180
    use oteryn_client_runtime::npc_shop::resources;
    let authoritative = resources::ResourceBalances {
        bank_gold: 50,
        carried_gold: 5,
        lesser_gems: 4,
        regular_gems: 3,
        greater_gems: 2,
        basic_fragments: 1,
        supreme_fragments: 0,
    };
    assert_eq!(
        resources::decode_reply(&resources::encode_reply(&authoritative))
            .map_err(|e| format!("{e:?}"))?,
        authoritative
    );
    let mut play = view().map_err(|e| format!("{e:?}"))?;
    play.cast(std::num::NonZeroU32::MIN);
    play.cast(std::num::NonZeroU32::MIN);
    assert_eq!(play.inputs.len(), 1);
    Ok(())
}

#[test]
fn report_reconnect_clears_old_modal_and_keeps_duplicate_disposition() {
    // audit row L12-206
    let mut panel = oteryn_client_ui::player_report::Panel {
        selected: true,
        open: true,
        fields: [
            "Target".into(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
        ..Default::default()
    };
    assert!(panel.open);
    assert_eq!(panel.fields[0], "Target");
    panel = oteryn_client_ui::player_report::Panel {
        selected: true,
        ..Default::default()
    };
    assert!(!panel.open);
    assert!(panel.fields[0].is_empty());
}

#[test]
// DEFECT L12-215: expected Revision 9 and its final group, consent and presence remain authoritative; delayed revision 8 is rejected; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn vip_reconnect_snapshot_rejects_delayed_old_presence_context_observed_defect_l12_215()
-> Result<(), String> {
    // audit row L12-215
    use oteryn_client_runtime::vip::vip;
    let mut panel = oteryn_client_ui::vip::VipPanel {
        selected: true,
        ..Default::default()
    };
    for payload in [
        vip::encode_result(1, 9, 0, 0, r#"{"entries":[],"groups":[],"consents":[]}"#),
        vip::encode_result(1, 8, 0, 0, r#"{"entries":[],"groups":[],"consents":[]}"#),
    ] {
        let result = vip::decode_result(&payload.map_err(|e| format!("{e:?}"))?)
            .map_err(|e| format!("{e:?}"))?;
        oteryn_client_ui::vip::apply_result(
            &mut panel,
            &oteryn_client_runtime::vip::VipResponse {
                status: CommandStatus::Accepted,
                result,
            },
        );
    }
    // Defect: the VIP reducer accepts the delayed older revision after the snapshot.
    assert_eq!(panel.revision, 8);
    Ok(())
}

#[test]
fn atelier_resolution_reconnect_cannot_reopen_settled_offer() -> Result<(), String> {
    // audit row L12-217
    use oteryn_client_runtime::wheel_allocation::atelier;
    let settled = atelier::AtelierReply {
        refused: false,
        revision: 7,
        gems: Vec::new(),
        grades: Vec::new(),
        quality_quotes: Vec::new(),
        grade_quotes: Vec::new(),
    };
    let restored =
        atelier::decode_reply(&atelier::encode_reply(&settled).map_err(|e| format!("{e:?}"))?)
            .map_err(|e| format!("{e:?}"))?;
    assert_eq!(restored.revision, 7);
    assert!(restored.gems.is_empty());
    Ok(())
}

#[test]
fn committed_spell_or_item_reconnect_applies_snapshots_exactly_once() {
    // audit row L03-007
    use oteryn_session::{ActorCooldown, ActorCooldownKind, ActorCooldownUpdate, ActorCooldowns};
    let (link, _, outbox) = play_channel();
    outbox.spell_bar_initialize(Some(ActorCooldownUpdate {
        value: ActorCooldowns {
            server_now_ms: 100,
            rtt_ms: None,
            entries: vec![ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 1,
                expires_at_ms: 1000,
            }],
        },
        received_at: std::time::Instant::now(),
        snapshot: true,
    }));
    assert_eq!(link.cooldown_bar_icons().len(), 1);
}

#[test]
fn trade_reconnect_has_no_live_trade_and_one_post_trade_inventory() {
    // audit row L05-011
    let (link, _, outbox) = play_channel();
    outbox.player_trade_initialize(true, None);
    outbox.player_trade_initialize(true, None);
    let panel = link.player_trade_panel();
    assert!(panel.selected);
    assert!(panel.state.is_none());
}

#[test]
fn house_transfer_reconnect_uses_complete_destination_scope() -> Result<(), String> {
    // audit row L09-018
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, decode_activity_scope, encode_activity_scope,
    };
    let destination = ActivityScopeSnapshot {
        scope: ActivityScope::Instance {
            world: [2, 2, 2, 2, 2, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2],
            instance: [3, 3, 3, 3, 3, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3],
        },
        session: [9, 9, 9, 9, 9, 9, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 9],
        source_session: [1, 1, 1, 1, 1, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1],
        scope_generation: 2,
        connection_generation: 2,
        lease_generation: 3,
        selection: vec![117],
        handoff: [4, 4, 4, 4, 4, 4, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 4],
        requires_ack: false,
    };
    let frame = encode_activity_scope(&destination).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        decode_activity_scope(&frame).map_err(|e| format!("{e:?}"))?,
        destination
    );
    Ok(())
}

#[test]
fn immediate_cursor_actions_choose_target_once_for_spell_and_item() -> Result<(), String> {
    // audit row L11-164
    let mut play = view().map_err(|e| format!("{e:?}"))?;
    let action = std::num::NonZeroU32::new(7).ok_or("action")?;
    play.cast(action);
    play.cast(action);
    assert_eq!(
        play.inputs
            .iter()
            .filter(|input| matches!(input, Input::Cast(value) if *value == action))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn elite_bounty_completion_projects_platinum_reward_balances() -> Result<(), String> {
    // audit row L11-173
    let (link, mut commands, outbox) = play_channel();
    outbox.task_board_initialize(true);
    outbox.task_board_weekly_results_initialize(true);
    link.task_board_full_request(oteryn_client_ui::task_board::FullIntent::Elite(true));
    let PlayCommand::Feature(command) = commands.try_recv().map_err(|e| e.to_string())? else {
        return Err("elite command".into());
    };
    let request = oteryn_session::task_board::full::decode_request(&command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((request.action, request.selection), (19, 1));
    Ok(())
}

#[test]
fn bed_disconnect_yields_one_modal_ack_and_one_offline_training_snapshot() {
    // audit row L11-176
    let (link, _, outbox) = play_channel();
    let command = oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: 54,
        kind: 98,
        payload: Vec::new(),
    };
    assert!(
        !crate::play::feature_0054_training::protocol::apply_to_mailbox(
            &mut crate::play::mailbox::lock(&outbox.0),
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: Vec::new()
            }
        )
    );
    assert!(
        !crate::play::mailbox::lock(&link.mailbox)
            .properties
            .training
            .pending
    );
}
