use super::*;

#[test]
fn vip_list_retry_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[43]).await?;
        link.vip_request(oteryn_client_ui::vip::Intent::Add("Alice".into()));
        let (id, _) = peer.request(wire::vip::COMMAND_TYPE_VIP_LIST).await?;
        let reply = wire::vip::encode_result(1, 7, 0, 0, "").map_err(|_| "VIP receipt")?;
        peer.reply(id, CommandStatus::Accepted, &reply).await?;
        let (list, _) = peer.request(wire::vip::COMMAND_TYPE_VIP_QUERY).await?;
        link.request_logout();
        peer.reply(list, CommandStatus::Rejected, &[]).await?;
        peer.refuse_logout().await
    })
}

/// The server answered before it decided on the logout, and it refused the logout.
#[test]
fn a_late_prey_refresh_fills_the_panel() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[140]).await?;
        link.prey_request(oteryn_client_ui::prey::Intent::Refresh);
        let (id, _) = peer.request(wire::prey::COMMAND_TYPE_PREY).await?;
        let reply = wire::prey::encode_reply(&wire::prey::Reply {
            status: 0,
            wildcard_balance: 5,
            slots: vec![],
            list_size: 9,
            expansion_owned: false,
            offered_today: vec![],
            offered_next: String::new(),
        })
        .map_err(|_| "Prey refresh")?;
        interrupt(&link, &mut peer, id, &reply).await?;
        assert!(
            link.prey_panel()
                .confirmed
                .is_some_and(|reply| reply.wildcard_balance == 5)
        );
        assert!(link.prey_panel().pending.is_none());
        Ok(())
    })
}

#[test]
fn legacy_badge_query_fallback_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[199]).await?;
        assert!(
            link.cyclopedia_character_request(
                oteryn_client_ui::cyclopedia_character::Intent::Badges
            )
        );
        let (id, payload) = peer.request(387).await?;
        assert!(!payload.is_empty());
        link.request_logout();
        peer.reply(id, CommandStatus::Rejected, &[]).await?;
        peer.refuse_logout().await
    })
}

#[test]
fn boss_collect_all_refresh_of_the_displayed_group_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        use oteryn_client_runtime::boss_rewards::{BossRewardsCommand, boss_rewards};
        let (link, mut peer) = fixture(&[4, 117, 224]).await?;
        link.commands.send(PlayCommand::BossRewards(
            BossRewardsCommand::CollectAllAndRefresh([1; 16]),
        ))?;
        let (id, _) = peer
            .request(boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL)
            .await?;
        let reply = boss_rewards::encode_collect_reply(&boss_rewards::CollectReply {
            status: boss_rewards::BossRewardStatus::Ok,
            moved: 1,
            remaining: 1,
        })
        .map_err(|_| "partial collection")?;
        interrupt(&link, &mut peer, id, &reply).await
    })
}
