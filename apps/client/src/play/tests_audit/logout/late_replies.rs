//! A reply already on its way is applied while the server still decides on the logout.
use super::*;
use oteryn_session::player_typing::COMMAND_TYPE_PLAYER_TYPING;

#[test]
fn a_typing_start_in_flight_is_confirmed_and_can_be_stopped() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[7, 233]).await?;
        link.chat_composer(true, "hello".into());
        let (id, _) = peer.request(COMMAND_TYPE_PLAYER_TYPING).await?;
        interrupt(&link, &mut peer, id, &[]).await?;
        assert!(
            lock(&link.mailbox).player_typing.own_typing,
            "the confirmed start was thrown away"
        );
        link.chat_composer(false, String::new());
        peer.request(COMMAND_TYPE_PLAYER_TYPING).await?;
        Ok(())
    })
}

#[test]
fn a_saved_exiva_setting_asks_for_a_refresh() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[147]).await?;
        link.exiva_request(vec![0, 1]);
        let (id, _) = peer.request(exiva::COMMAND_TYPE_EXIVA_SETTINGS).await?;
        interrupt(&link, &mut peer, id, &[1]).await?;
        let mailbox = lock(&link.mailbox);
        assert_eq!(
            (mailbox.exiva.pending, mailbox.exiva.error),
            (false, Some("Exiva settings saved; refresh the list"))
        );
        Ok(())
    })
}

#[test]
fn a_saved_vip_change_asks_for_a_refresh() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[43]).await?;
        link.vip_request(oteryn_client_ui::vip::Intent::Add("Alice".into()));
        let (id, _) = peer.request(wire::vip::COMMAND_TYPE_VIP_LIST).await?;
        let reply = wire::vip::encode_result(1, 7, 0, 0, "").map_err(|_| "VIP receipt")?;
        interrupt(&link, &mut peer, id, &reply).await?;
        let mailbox = lock(&link.mailbox);
        assert!(!mailbox.vip.pending);
        assert_eq!(
            mailbox.vip.feedback.as_deref(),
            Some("VIP change saved; list refresh failed. Refresh to try again.")
        );
        Ok(())
    })
}

fn own_guild() -> guild::GuildSummary {
    guild::GuildSummary {
        guild: [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16],
        name: "Guild Name".into(),
        state: 1,
        revision: 3,
        own_rank: 1,
        title: String::new(),
        message: String::new(),
        ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
    }
}

fn accepted_guild_change() -> Result<Vec<u8>, WireError> {
    Ok(
        guild::encode_guild_intent_result(&guild::GuildIntentResult {
            code: 1,
            guild: own_guild().guild,
            revision: Some(4),
        })
        .map_err(|_| "guild receipt")?,
    )
}

#[test]
fn an_accepted_guild_change_keeps_its_result() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[40]).await?;
        lock(&link.mailbox).guild.own = Some(own_guild());
        link.guild_request(oteryn_client_ui::guild::Intent::Leave);
        let (id, _) = peer.request(guild::COMMAND_TYPE_GUILD_INTENT).await?;
        interrupt(&link, &mut peer, id, &accepted_guild_change()?).await?;
        let mailbox = lock(&link.mailbox);
        assert!(!mailbox.guild.pending);
        assert_eq!(
            mailbox.guild.feedback.as_deref(),
            Some("Decision confirmed; refresh to see current membership")
        );
        Ok(())
    })
}

#[test]
fn a_saved_guild_message_is_not_offered_again() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[40, guild::CAPABILITY_GUILD_TEXT_V1]).await?;
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.chat.pending = true;
            mailbox.chat.text = "!setmotd Open hunt".into();
        }
        let edit = oteryn_client_ui::guild::request_message(&own_guild(), "Open hunt")?;
        link.commands.send(PlayCommand::Guild(edit))?;
        let (id, _) = peer.request(guild::COMMAND_TYPE_GUILD_TEXT_INTENT).await?;
        interrupt(&link, &mut peer, id, &accepted_guild_change()?).await?;
        let mailbox = lock(&link.mailbox);
        assert!(!mailbox.chat.pending);
        assert!(mailbox.chat.text.is_empty(), "{}", mailbox.chat.text);
        assert_eq!(
            mailbox.chat.feedback.as_deref(),
            Some("The current view is unavailable; refresh before editing")
        );
        Ok(())
    })
}

#[test]
fn an_accepted_prey_change_asks_for_the_current_state() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[140]).await?;
        let request = wire::prey::Request::ListReroll { slot: 1 };
        lock(&link.mailbox).prey.pending = Some(request.clone());
        link.commands.send(PlayCommand::Prey(request))?;
        let (id, _) = peer.request(wire::prey::COMMAND_TYPE_PREY).await?;
        let reply = wire::prey::encode_reply(&wire::prey::Reply {
            status: 0,
            wildcard_balance: 1,
            slots: Vec::new(),
            list_size: 9,
            expansion_owned: false,
            offered_today: Vec::new(),
            offered_next: String::new(),
        })
        .map_err(|_| "prey receipt")?;
        interrupt(&link, &mut peer, id, &reply).await?;
        let mailbox = lock(&link.mailbox);
        assert_eq!(mailbox.prey.pending, None);
        assert_eq!(
            mailbox.prey.feedback,
            Some("Current Prey state is unavailable. Refresh before sending another action.")
        );
        Ok(())
    })
}

#[test]
fn a_boss_reward_collection_keeps_its_receipt() -> Result<(), WireError> {
    wire_test(async {
        use oteryn_client_runtime::boss_rewards::boss_rewards;
        let (link, mut peer) = fixture(&[4, 117, 224]).await?;
        lock(&link.mailbox).boss_rewards.death = [1; 16];
        link.boss_rewards_request(oteryn_client_ui::boss_rewards::Intent::CollectGroup);
        let (id, _) = peer
            .request(boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL)
            .await?;
        let collected = boss_rewards::CollectReply {
            status: boss_rewards::BossRewardStatus::Ok,
            moved: 1,
            remaining: 1,
        };
        let reply = boss_rewards::encode_collect_reply(&collected).map_err(|_| "collection")?;
        interrupt(&link, &mut peer, id, &reply).await?;
        let mailbox = lock(&link.mailbox);
        assert!(!mailbox.boss_rewards.pending);
        assert_eq!(mailbox.boss_rewards.collection_receipt, Some(collected));
        assert_eq!(mailbox.boss_rewards.feedback, None);
        Ok(())
    })
}

/// The first exchange answered the shrine; whether the reward read ran is not known here.
#[test]
fn an_interrupted_multi_step_command_reports_an_unknown_outcome() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[182]).await?;
        let (returner, _) = peer.request(wire::daily_reward::returner::QUERY).await?;
        peer.reply(returner, CommandStatus::Rejected, &[]).await?;
        link.daily_reward_request(oteryn_client_ui::daily_reward::Intent::Refresh);
        let (id, _) = peer
            .request(wire::world_object::COMMAND_TYPE_USE_INTENT)
            .await?;
        let reply =
            wire::world_object::encode_use_result(wire::world_object::UseDisposition::Committed)
                .map_err(SessionError::from)?;
        interrupt(&link, &mut peer, id, &reply).await?;
        let mailbox = lock(&link.mailbox);
        assert!(!mailbox.daily_reward.pending);
        assert_eq!(
            mailbox.daily_reward.feedback,
            Some("Outcome unknown. Refresh to check.")
        );
        Ok(())
    })
}
