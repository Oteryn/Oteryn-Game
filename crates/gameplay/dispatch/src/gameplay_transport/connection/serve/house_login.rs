//! A login straight into a House. The client keeps its earlier domains over a handoff on the
//! same socket, but has none after a login: every domain it selected must be in this snapshot,
//! or it refuses the join.
use super::*;
use crate::gameplay_transport::item_view::ItemViewSnapshotDomain as OwnedDomain;
use oteryn_protocol_oteryn::{pvp_expert, quest_log};

/// Adds each selected domain that the House bootstrap has not already prepared, in the state an
/// ordinary join gives it. The returned combat state is recorded once the snapshot was written.
pub(super) async fn complete<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    domains: &mut Vec<OwnedDomain>,
) -> Result<Option<(u64, ActorCombatState)>, ServeEnd> {
    let selected = admitted.continuity.selected_capabilities;
    super::analyser::snapshot(authority, admitted, domains).await?;
    channel(authority, actor, admitted, domains).await?;
    account(authority, actor, admitted, domains).await?;
    let combat = if selected.domain_selected(STATE_DOMAIN_ACTOR_COMBAT_STATE) {
        let state = authority
            .observe_combat_state(actor, admitted.game_session_id)
            .await
            .ok_or_else(|| missing("combat"))?;
        let (revision, payload) = admitted
            .continuity
            .combat
            .snapshot(&state)
            .ok_or_else(|| missing("combat_encode"))?;
        domains.push(OwnedDomain {
            domain_id: STATE_DOMAIN_ACTOR_COMBAT_STATE,
            revision,
            snapshot_type: SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
            payload,
        });
        Some((revision, state))
    } else {
        None
    };
    if selected.domain_selected(pvp_expert::STATE_DOMAIN_EXPERT_FIGHT_MODES) {
        // The stored expert mode is read for a Channel actor only. The House shows the safe
        // default; it is not recorded as sent, so the join after the House exit reads again.
        let state = pvp_expert::ExpertFightModes {
            modes: combat.map_or(
                oteryn_protocol_oteryn::attack::FightModes::DEFAULT,
                |sent| sent.1.modes,
            ),
            expert: pvp_expert::ExpertMode::Dove,
        };
        let revision = &mut admitted.continuity.combat.expert_revision;
        *revision = revision
            .checked_add(1)
            .ok_or_else(|| missing("expert_revision"))?;
        domains.push(OwnedDomain {
            domain_id: pvp_expert::STATE_DOMAIN_EXPERT_FIGHT_MODES,
            revision: *revision,
            snapshot_type: 1,
            payload: pvp_expert::encode_expert_fight_modes(&state),
        });
    }
    Ok(combat)
}

/// Facts of the Channel and its World.
async fn channel<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    domains: &mut Vec<OwnedDomain>,
) -> Result<(), ServeEnd> {
    use oteryn_protocol_oteryn::{channel_list, presentation};
    let selected = admitted.continuity.selected_capabilities;
    if selected.domain_selected(channel_list::STATE_DOMAIN_CHANNEL_LIST) {
        domains.push(OwnedDomain {
            domain_id: channel_list::STATE_DOMAIN_CHANNEL_LIST,
            revision: 1,
            snapshot_type: 1,
            payload: authority
                .channel_list()
                .ok_or_else(|| missing("channel_list"))?,
        });
    }
    if selected.contains(CAPABILITY_WORLD_LIGHT_V1) {
        let reading = authority
            .world_clock_utc_ms()
            .and_then(|now| WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS).reading(now))
            .ok_or_else(|| missing("world_clock"))?;
        domains.push(OwnedDomain {
            domain_id: STATE_DOMAIN_WORLD_CLOCK,
            revision: admitted.continuity.world_clock_revision,
            snapshot_type: SNAPSHOT_TYPE_WORLD_CLOCK_V1,
            payload: encode_world_clock(reading).map_err(|_| missing("world_clock_encode"))?,
        });
    }
    if selected.contains(CAPABILITY_WORLD_WEATHER_V1) {
        let place = authority
            .observe(actor)
            .await
            .ok_or_else(|| missing("weather_place"))?;
        let weather = observe_weather(authority, place.actor_position);
        domains.push(OwnedDomain {
            domain_id: STATE_DOMAIN_WORLD_WEATHER,
            revision: admitted.continuity.world_weather_revision,
            snapshot_type: SNAPSHOT_TYPE_WORLD_WEATHER_V1,
            payload: encode_world_weather(weather).map_err(|_| missing("weather_encode"))?,
        });
    }
    for (capability, domain_id) in [
        (
            presentation::CAPABILITY_ITEM_EFFECTS_V1,
            presentation::STATE_DOMAIN_ITEM_EFFECTS,
        ),
        (
            presentation::CAPABILITY_AMBIENT_SOUND_V1,
            presentation::STATE_DOMAIN_AMBIENT_SOUND,
        ),
    ] {
        if selected.contains(capability) && domains.iter().all(|sent| sent.domain_id != domain_id) {
            domains.push(OwnedDomain {
                domain_id,
                revision: 0,
                snapshot_type: 1,
                payload: Vec::new(),
            });
        }
    }
    Ok(())
}

/// Facts of the account and the Character.
async fn account<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    domains: &mut Vec<OwnedDomain>,
) -> Result<(), ServeEnd> {
    let selected = admitted.continuity.selected_capabilities;
    if selected.domain_selected(STATE_DOMAIN_ACTOR_VITALS)
        && domains
            .iter()
            .all(|sent| sent.domain_id != STATE_DOMAIN_ACTOR_VITALS)
        && let (Some((revision, vitals)), _) =
            authority.observe_join_vitals(actor, *admitted, true).await
    {
        domains.push(OwnedDomain {
            domain_id: STATE_DOMAIN_ACTOR_VITALS,
            revision,
            snapshot_type: SNAPSHOT_TYPE_ACTOR_VITALS_V1,
            payload: encode_actor_vitals(&vitals).map_err(|_| missing("vitals_encode"))?,
        });
        admitted.continuity.vitals_revision = revision;
    }
    if let Some(revision) = admitted
        .continuity
        .achievement_notice_revision
        .filter(|_| selected.domain_selected(STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES))
    {
        let observed = super::setup::retry_projection(async || {
            authority.observe_achievement_notice_facts(*admitted).await
        })
        .await
        .ok_or_else(|| missing("achievement_notices"))?;
        domains.push(OwnedDomain {
            domain_id: STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
            revision,
            snapshot_type: SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1,
            payload: encode_achievement_notices_snapshot(observed.watermark),
        });
    }
    if selected.domain_selected(STATE_DOMAIN_QUEST_LOG) {
        let observation = authority
            .observe_quest_log(actor, admitted.game_session_id, None)
            .await;
        super::refresh::restore_quest_tracker(authority, admitted, &observation).await;
        let (_, log) = QuestLogState::snapshot(
            &mut admitted.continuity.quest_log,
            observation,
            selected.contains(
                oteryn_protocol_oteryn::personal_map_marks::CAPABILITY_PERSONAL_MAP_MARKS_V1,
            ),
            selected.contains(quest_log::CAPABILITY_QUEST_MISSION_TRACKING_V1),
        )
        .map_err(|_| missing("quest_log"))?;
        domains.push(OwnedDomain {
            domain_id: STATE_DOMAIN_QUEST_LOG,
            revision: log.to,
            snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
            payload: log.payload,
        });
    }
    if selected.domain_selected(STATE_DOMAIN_CHAT) {
        let rooms = authority
            .prepare_snapshot_chat(actor, *admitted, true, false)
            .await
            .map_err(|_| missing("chat"))?;
        let revision = admitted
            .continuity
            .chat_revision
            .checked_add(1)
            .ok_or_else(|| missing("chat_revision"))?;
        admitted.continuity.chat_revision = revision;
        let (snapshot_type, payload) =
            crate::gameplay_transport::guild_chat::wire::snapshot(authority, *admitted, rooms)
                .await
                .ok_or_else(|| missing("chat_rooms"))?;
        domains.push(OwnedDomain {
            domain_id: STATE_DOMAIN_CHAT,
            revision,
            snapshot_type,
            payload,
        });
    }
    // The caster's own chat of a live cast, as the ordinary join opens it.
    if selected.contains(291) && selected.contains(290) {
        domains.push(OwnedDomain {
            domain_id: 103,
            revision: 1,
            snapshot_type: 1,
            payload: oteryn_protocol_oteryn::cast::Message::CasterChatEmpty
                .encode()
                .map_err(|_| missing("cast_chat"))?,
        });
    }
    Ok(())
}

fn missing(domain: &'static str) -> ServeEnd {
    command::house_disconnected("house_transfer.join.login_snapshot", domain)
}
