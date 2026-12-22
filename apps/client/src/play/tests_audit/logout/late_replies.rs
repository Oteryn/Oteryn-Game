//! A reply already on its way is applied while the server still decides on the logout.
use super::*;
use oteryn_session::player_typing::COMMAND_TYPE_PLAYER_TYPING;

#[test]
fn a_typing_start_in_flight_is_confirmed_and_can_be_stopped() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[233]).await?;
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
