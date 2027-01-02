use super::*;
const DEATH: [u8; 16] = [7; 16];

#[test]
fn requests_encode_every_server_command_with_the_contract_layout() -> Result<(), String> {
    let mut panel = BossRewardsPanel {
        selected: true,
        death: DEATH,
        after_ordinal: 9,
        selected_ordinal: 3,
        ..Default::default()
    };
    let cases = [
        (Intent::Browse, 428),
        (Intent::Take, 429),
        (Intent::CollectGroup, 430),
        (Intent::CollectAll, 430),
    ];
    for (intent, kind) in cases {
        let command = request(&mut panel, intent).ok_or("valid fixture")?;
        let (actual_kind, bytes) = match command {
            BossRewardsCommand::Browse(value) => (
                boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
                boss_rewards::encode_browse_request(&value)
                    .map_err(|error| format!("encode: {error:?}"))?,
            ),
            BossRewardsCommand::Take(value) => (
                boss_rewards::COMMAND_TYPE_BOSS_REWARD_TAKE,
                boss_rewards::encode_take_request(&value)
                    .map_err(|error| format!("encode: {error:?}"))?,
            ),
            BossRewardsCommand::CollectAll(value) => (
                boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
                boss_rewards::encode_collect_all_request(&value)
                    .map_err(|error| format!("encode: {error:?}"))?,
            ),
            BossRewardsCommand::CollectAllAndRefresh(_) => {
                return Err("collect all from an unbrowsed panel requested a refresh".into());
            }
        };
        assert_eq!(actual_kind, kind);
        assert_eq!(bytes[0], 1);
        assert_eq!(bytes.len(), if kind == 430 { 17 } else { 19 });
        panel.pending = false;
    }
    Ok(())
}

#[test]
fn server_encoded_browse_and_collection_replies_reduce_into_panel_state() -> Result<(), String> {
    let encoded = boss_rewards::encode_browse_reply(&boss_rewards::BrowseReply {
        status: boss_rewards::BossRewardStatus::Ok,
        death: DEATH,
        expires_at_unix_ms: 42,
        rows: vec![boss_rewards::RewardRow {
            ordinal: 3,
            definition_reference: 901,
            quantity: 2,
        }],
        more: true,
    })
    .map_err(|error| format!("server codec: {error:?}"))?;
    let reply = boss_rewards::decode_browse_reply(&encoded)
        .map_err(|error| format!("client codec: {error:?}"))?;
    let mut panel = BossRewardsPanel {
        selected: true,
        pending: true,
        ..Default::default()
    };
    assert!(apply_result(
        &mut panel,
        &BossRewardsResponse {
            item_names: Default::default(),
            status: CommandStatus::Accepted,
            reply: Some(BossRewardsReply::Browse(reply))
        }
    ));
    assert_eq!(
        panel.browse.as_ref().ok_or("page")?.rows[0].definition_reference,
        901
    );
    assert!(panel_text(&panel).contains("item 901 x2"));
    let encoded = boss_rewards::encode_collect_reply(&boss_rewards::CollectReply {
        status: boss_rewards::BossRewardStatus::NoRoom,
        moved: 0,
        remaining: 2,
    })
    .map_err(|error| format!("server codec: {error:?}"))?;
    let reply = boss_rewards::decode_collect_reply(&encoded)
        .map_err(|error| format!("client codec: {error:?}"))?;
    assert!(!apply_result(
        &mut panel,
        &BossRewardsResponse {
            item_names: Default::default(),
            status: CommandStatus::Accepted,
            reply: Some(BossRewardsReply::Collect(reply))
        }
    ));
    assert!(
        panel
            .feedback
            .is_some_and(|value| value.contains("backpack"))
    );
    Ok(())
}

#[test]
fn partial_collection_counts_are_localized() {
    let panel = BossRewardsPanel {
        collection_receipt: Some(boss_rewards::CollectReply {
            status: boss_rewards::BossRewardStatus::Ok,
            moved: 2,
            remaining: 5,
        }),
        ..Default::default()
    };
    let text = crate::localization::with_language(crate::localization::Language::Es, || {
        panel_text(&panel)
    });
    assert!(text.contains("Se movieron 2. Quedan 5."), "{text}");
}

#[test]
fn a_reward_is_taken_only_from_the_death_whose_rewards_are_shown() {
    const OTHER: [u8; 16] = [8; 16];
    let mut panel = BossRewardsPanel {
        selected: true,
        death: OTHER,
        selected_ordinal: 3,
        browse: Some(boss_rewards::BrowseReply {
            status: boss_rewards::BossRewardStatus::Ok,
            death: DEATH,
            expires_at_unix_ms: 42,
            rows: Vec::new(),
            more: false,
        }),
        ..Default::default()
    };
    for intent in [Intent::Take, Intent::CollectGroup] {
        assert!(request(&mut panel, intent).is_none());
        assert!(!panel.pending);
        assert!(panel.feedback.is_some());
    }
    assert!(request(&mut panel, Intent::Browse).is_some());
    assert_eq!(
        panel.browse, None,
        "the rewards of the other death are gone"
    );
    panel.pending = false;
    panel.death = DEATH;
    assert!(request(&mut panel, Intent::Take).is_some());
}
