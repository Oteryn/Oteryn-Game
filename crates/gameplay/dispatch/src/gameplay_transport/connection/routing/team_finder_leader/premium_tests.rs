use super::super::team_finder_members;
use super::*;
use crate::foundation::{ChannelId, GameSessionId, WorldId};
use crate::gameplay_transport::{
    AdmissionRefusal, FirstEntryOutcome, FreshAdmissionAttempt, SessionContinuity,
};
use oteryn_protocol_oteryn::team_finder::{LeaderListing, TeamTarget, encode_upsert};
use oteryn_protocol_oteryn::team_finder_members as members;

struct Owner(Option<GameSessionId>);

impl FreshAdmissionAuthority for Owner {
    async fn admit(
        &self,
        _attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn team_finder_is_premium(&self, session: GameSessionId) -> bool {
        self.0 == Some(session)
    }

    async fn team_finder_leader(
        &self,
        _admitted: AdmittedSession,
        _command: u64,
        _listing: Option<LeaderListing>,
    ) -> Option<bool> {
        Some(true)
    }

    async fn team_finder_members_command(
        &self,
        _admitted: AdmittedSession,
        _command: u64,
        _command_type: u32,
        _payload: &[u8],
        _view: &mut crate::gameplay_transport::team_finder_members::SessionTeamFinderView,
    ) -> Option<(bool, Vec<u8>)> {
        Some((true, Vec::new()))
    }
}

#[test]
fn team_finder_routes_require_current_premium() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(check())
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "Team Finder route test panicked".to_owned())?
}

async fn check() -> Result<(), String> {
    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let admitted = AdmittedSession {
        game_session_id: GameSessionId::decode(&id).map_err(|error| format!("{error:?}"))?,
        world_id: WorldId::decode(&id).map_err(|error| format!("{error:?}"))?,
        channel_id: ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?,
        runtime_actor: None,
        first_entry: FirstEntryOutcome::NotApplicable,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    let listing = encode_upsert(LeaderListing {
        min_level: 8,
        max_level: 120,
        vocation_mask: 15,
        slots: 5,
        free_slots: 4,
        party_members_join: false,
        timestamp: 1_700_000_000,
        target: TeamTarget::Hunt { kind: 2, area: 9 },
    })
    .map_err(|error| format!("{error:?}"))?;
    let request = members::encode_member_action(members::MemberAction::Request { leader: 1 })
        .map_err(|error| format!("{error:?}"))?;
    let mut view = Default::default();
    let mut owner = Owner(None);
    let status = |reply| match reply {
        Some(Dispatch::Reply(status, payload)) if payload.is_empty() => Some(status),
        _ => None,
    };
    for expected in [
        CommandStatus::Rejected,
        CommandStatus::Accepted,
        CommandStatus::Rejected,
    ] {
        owner.0 = (expected == CommandStatus::Accepted).then_some(admitted.game_session_id);
        let leader = route(
            &owner,
            &admitted,
            ClientCommandView {
                command_id: 1,
                command_type: COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT,
                payload: &listing,
            },
        )
        .await;
        let member = team_finder_members::route(
            &owner,
            &admitted,
            ClientCommandView {
                command_id: 2,
                command_type: members::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
                payload: &request,
            },
            &mut view,
        )
        .await;
        assert_eq!(
            (status(leader), status(member)),
            (Some(expected), Some(expected))
        );
    }
    Ok(())
}
