//! A peer holds correlated replies while the real session worker receives Logout.
use super::*;
use crate::input::StepDir;
use crate::play::mailbox::lock;
use oteryn_session::{exiva, guild, party, stash};

struct Peer(DuplexStream);

impl Peer {
    async fn request(&mut self, kind: u32) -> Result<(u64, Vec<u8>), WireError> {
        let frame = oteryn_session::read_frame(&mut self.0).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(request.command_type, kind, "next wire command");
        Ok((request.command_id, request.payload.to_vec()))
    }

    async fn reply(
        &mut self,
        id: u64,
        status: CommandStatus,
        payload: &[u8],
    ) -> Result<(), WireError> {
        let frame = wire::encode_command_result(1, id + 34, id, status, payload)?;
        oteryn_session::write_frame(&mut self.0, &frame).await?;
        Ok(())
    }

    async fn refuse_logout(&mut self) -> Result<(), WireError> {
        let (id, _) = self.request(23).await?;
        let payload = wire::logout::encode_logout_result(LogoutResult::InFight {
            retry_after_ms: 3000,
        })
        .map_err(|_| "logout refusal")?;
        self.reply(id, CommandStatus::Rejected, &payload).await
    }
}

async fn fixture(features: &[u32]) -> Result<(PlayLink, Peer), WireError> {
    let mut caps = vec![6, 21];
    caps.extend_from_slice(features);
    caps.sort_unstable();
    let (session, peer) = wire_admission(1, &caps, None).await?;
    let (link, commands, outbox) = play_channel();
    tokio::spawn(run_session(session?, commands, outbox));
    while lock(&link.mailbox).scope_session.is_none() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    Ok((link, Peer(peer)))
}

async fn refusal(link: &PlayLink) {
    loop {
        match link.poll() {
            Some(PlayEvent::LogoutRefused(Some(LogoutResult::InFight { .. }))) => return,
            Some(PlayEvent::Ended(class)) => {
                unreachable!("session ended during refusal: {class:?}")
            }
            _ => tokio::time::sleep(Duration::from_millis(1)).await,
        }
    }
}

async fn interrupt(
    link: &PlayLink,
    peer: &mut Peer,
    id: u64,
    payload: &[u8],
) -> Result<(), WireError> {
    link.request_logout();
    peer.reply(id, CommandStatus::Accepted, payload).await?;
    peer.refuse_logout().await?;
    refusal(link).await;
    Ok(())
}

#[test]
fn guild_invitations_stop_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[40]).await?;
        link.guild_request(oteryn_client_ui::guild::Intent::RefreshOwn);
        let (id, _) = peer.request(guild::COMMAND_TYPE_GUILD_QUERY).await?;
        let own = guild::encode_guild_query_result(&guild::GuildQueryResult::Own(None))
            .map_err(|_| "guild own")?;
        interrupt(&link, &mut peer, id, &own).await
    })
}

#[test]
fn guild_roster_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[40]).await?;
        link.guild_request(oteryn_client_ui::guild::Intent::RefreshOwn);
        let (id, _) = peer.request(guild::COMMAND_TYPE_GUILD_QUERY).await?;
        let own = guild::encode_guild_query_result(&guild::GuildQueryResult::Own(Some(
            guild::GuildSummary {
                guild: [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16],
                name: "Guild Name".into(),
                state: 1,
                revision: 3,
                own_rank: 1,
                title: String::new(),
                message: String::new(),
                ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
            },
        )))
        .map_err(|_| "guild summary")?;
        peer.reply(id, CommandStatus::Accepted, &own).await?;
        let (id, payload) = peer.request(guild::COMMAND_TYPE_GUILD_QUERY).await?;
        assert_eq!(
            guild::decode_guild_query(&payload).map_err(|_| "guild query")?,
            guild::GuildQuery::Invitations
        );
        let invitations =
            guild::encode_guild_query_result(&guild::GuildQueryResult::Invitations(vec![]))
                .map_err(|_| "guild invitations")?;
        interrupt(&link, &mut peer, id, &invitations).await
    })
}

#[test]
fn vip_add_refresh_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[43]).await?;
        link.vip_request(oteryn_client_ui::vip::Intent::Add("Alice".into()));
        let (id, _) = peer.request(wire::vip::COMMAND_TYPE_VIP_LIST).await?;
        let reply = wire::vip::encode_result(1, 7, 0, 0, "").map_err(|_| "VIP receipt")?;
        interrupt(&link, &mut peer, id, &reply).await
    })
}

#[test]
fn exiva_follow_up_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[147]).await?;
        link.exiva_request(vec![0, 1]);
        let (id, _) = peer.request(exiva::COMMAND_TYPE_EXIVA_SETTINGS).await?;
        interrupt(&link, &mut peer, id, &[1]).await
    })
}

#[test]
fn party_mutation_refresh_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[42]).await?;
        link.party_request(oteryn_client_ui::party::Intent::Leave);
        let (id, _) = peer.request(party::COMMAND_TYPE_PARTY_INTENT).await?;
        let reply =
            party::encode_party_result(&party::PartyResult::refused(party::PartyDisposition::Ok))
                .map_err(|_| "party reply")?;
        interrupt(&link, &mut peer, id, &reply).await
    })
}

#[test]
fn party_leader_skull_query_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[42, 134, 592]).await?;
        link.use_shared_frontend();
        link.party_own_character("Alice");
        link.open_shared_party();
        link.party_request(oteryn_client_ui::party::Intent::Refresh);
        let (id, _) = peer.request(party::COMMAND_TYPE_PARTY_QUERY).await?;
        let reply = party::encode_party_result(&party::PartyResult {
            members: vec![party::PartyEntry {
                list: vec![],
                handle: 1,
                name: "Alice".into(),
                leader: true,
                expires_at: 0,
                party_spell_remaining_ms: None,
                channel: None,
            }],
            ..party::PartyResult::refused(party::PartyDisposition::Ok)
        })
        .map_err(|_| "party leader reply")?;
        link.request_logout();
        peer.reply(id, CommandStatus::Accepted, &reply).await?;
        let (logout, _) = peer.request(23).await?;
        assert!(
            link.party_panel().state.is_none(),
            "late party reply applied"
        );
        let refusal_payload = wire::logout::encode_logout_result(LogoutResult::InFight {
            retry_after_ms: 3000,
        })
        .map_err(|_| "logout refusal")?;
        peer.reply(logout, CommandStatus::Rejected, &refusal_payload)
            .await?;
        refusal(&link).await;
        assert!(
            link.party_panel().state.is_some(),
            "held roster did not apply after refusal"
        );
        let (icons, payload) = peer.request(155).await?;
        assert!(payload.is_empty());
        peer.reply(icons, CommandStatus::Rejected, &[]).await?;
        Ok(())
    })
}

#[test]
fn prey_reroll_refresh_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[140]).await?;
        link.commands
            .send(PlayCommand::Prey(wire::prey::Request::ListReroll {
                slot: 1,
            }))?;
        let (id, _) = peer.request(wire::prey::COMMAND_TYPE_PREY).await?;
        interrupt(&link, &mut peer, id, &[]).await
    })
}

#[test]
fn partial_boss_collect_group_stops_at_logout() -> Result<(), WireError> {
    wire_test(async {
        use oteryn_client_runtime::boss_rewards::boss_rewards;
        let (link, mut peer) = fixture(&[4, 117, 224]).await?;
        lock(&link.mailbox).boss_rewards.death = [1; 16];
        link.boss_rewards_request(oteryn_client_ui::boss_rewards::Intent::CollectGroup);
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

#[test]
fn daily_reward_shrine_follow_up_stops_at_logout() -> Result<(), WireError> {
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
        interrupt(&link, &mut peer, id, &reply).await
    })
}

#[test]
fn reverse_stash_does_not_publish_a_partial_page_at_logout() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[62]).await?;
        link.stash_reverse();
        let (id, _) = peer.request(stash::COMMAND_TYPE_STASH_INTENT).await?;
        let reply = stash::encode_stash_reply(&stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            page: 0,
            has_more: true,
            rows: vec![],
            stowed_quantity: 0,
            transaction: None,
        })
        .map_err(|_| "stash page")?;
        interrupt(&link, &mut peer, id, &reply).await?;
        assert_eq!(link.stash_panel().last_server_page, None);
        Ok(())
    })
}

async fn hold_exiva(link: &PlayLink, peer: &mut Peer) -> Result<u64, WireError> {
    link.exiva_request(vec![5]);
    Ok(peer.request(exiva::COMMAND_TYPE_EXIVA_SETTINGS).await?.0)
}

#[test]
fn discarded_step_releases_keyboard_walking_after_logout_refusal() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[147]).await?;
        let id = hold_exiva(&link, &mut peer).await?;
        let mut view = crate::play::tests::view()?;
        view.arrow(StepDir::East);
        view.tick(&link).map_err(|end| format!("{end:?}"))?;
        assert!(view.in_flight);
        link.request_logout();
        peer.reply(id, CommandStatus::Accepted, &[2, 0, 0]).await?;
        peer.refuse_logout().await?;
        while view.logout_line.is_none() {
            view.tick(&link).map_err(|end| format!("{end:?}"))?;
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        view.arrow(StepDir::West);
        view.tick(&link).map_err(|end| format!("{end:?}"))?;
        assert!(view.in_flight, "fresh West did not dispatch");
        let (_, payload) = peer.request(1).await?;
        assert_eq!(
            payload,
            wire::world_spatial::encode_step_intent(StepDirection::West)
        );
        Ok(())
    })
}

#[test]
fn discarded_target_walk_releases_click_walking_after_logout_refusal() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[64, 147]).await?;
        let id = hold_exiva(&link, &mut peer).await?;
        let position = ActorPosition {
            x: 102,
            y: 200,
            floor: 7,
        };
        assert!(link.request_target_walk(position));
        interrupt(&link, &mut peer, id, &[2, 0, 0]).await?;
        assert!(link.request_target_walk(ActorPosition { y: 201, ..position }));
        Ok(())
    })
}

#[test]
fn discarded_channel_switch_status_can_be_requested_after_logout_refusal() -> Result<(), WireError>
{
    wire_test(async {
        let (link, mut peer) = fixture(&[147, 512]).await?;
        let id = hold_exiva(&link, &mut peer).await?;
        link.channel_switch_open();
        link.channel_switch_close();
        interrupt(&link, &mut peer, id, &[2, 0, 0]).await?;
        link.channel_switch_open();
        peer.request(wire::channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_STATUS)
            .await?;
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[path = "logout/bevy.rs"]
mod bevy;

#[path = "logout/continuations.rs"]
mod continuations;

#[path = "logout/exchange_transitions.rs"]
mod exchange_transitions;

#[path = "logout/late_replies.rs"]
mod late_replies;

#[path = "logout/refused_requests.rs"]
pub(in crate::play) mod refused_requests;
