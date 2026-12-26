//! Reconcile the original reservation without dispatching the command again.
use super::AdmittedSession;
#[cfg(test)]
#[allow(unused_imports)]
use super::{SessionCommandStream, SessionCommands};
use crate::durability::command_receipt::{LostCommandReply, ReplyReceipt};
use crate::gameplay_transport::connection::AdmissionRefusal;
#[cfg(test)]
#[allow(unused_imports)]
use crate::gameplay_transport::team_finder_leader::TeamFinderNotice;
use crate::gameplay_transport::{AdmissionRetryBudget, ComposedFreshAdmission};
use oteryn_gameplay_dispatch_social::gameplay_transport::team_finder_leader::TeamFinderNoticeDelivery as _;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::{ClientCommandView, team_finder};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn recover_reply_receipt(
        &self,
        retry: &AdmissionRetryBudget<'_>,
        lost: &AdmittedSession,
        last_applied_sequence: u64,
    ) -> Result<(), AdmissionRefusal> {
        use AdmissionRefusal::{Rejected, Unavailable};
        let ingress = &self.states.command_ingress;
        let Some((command, receipt)) = ingress.lost_reply_receipt(lost) else {
            return Ok(());
        };
        let fence = lost.item_fence.ok_or(Rejected)?;
        if fence.game_session_id != lost.game_session_id
            || fence.connection_generation.get() != lost.continuity.connection_generation
            || last_applied_sequence > lost.continuity.server_sequence
        {
            return Err(Rejected);
        }
        let reply = retry
            .retry_unavailable(async || {
                self.root
                    .read_lost_command_reply(fence, command, receipt)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?;
        let (rejected, payload) = match &reply {
            LostCommandReply::Stale => return Err(Rejected),
            LostCommandReply::Absent if receipt == ReplyReceipt::ContainerSort => (true, &[2][..]),
            LostCommandReply::Absent => (true, &[][..]),
            LostCommandReply::Stored { .. } if receipt == ReplyReceipt::ContainerSort => {
                (false, &[1][..])
            }
            LostCommandReply::Stored { rejected, payload } => (*rejected, payload.as_slice()),
        };
        let (_, notice) = ingress
            .finish_lost_reply(lost, command, receipt, rejected, payload)
            .ok_or(Unavailable)?;
        if let (
            LostCommandReply::Stored {
                rejected: false, ..
            },
            Some(notice),
        ) = (&reply, notice)
        {
            notice.publish(&self.social(), *lost);
        }
        Ok(())
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[test]
fn recovered_team_finder_notice_is_taken_only_once() -> Result<(), Box<dyn std::error::Error>> {
    let commands = SessionCommands::default();
    let mut lost = super::tests::session()?;
    let mut stream = SessionCommandStream::open(Some(&commands), &lost).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(super::CommandAction::Execute)
    ));
    stream.track_reply_receipt(ClientCommandView {
        command_id: 1,
        command_type: team_finder::COMMAND_TYPE_TEAM_FINDER_LEADER_REMOVE,
        payload: &[],
    });
    commands.remember_team_finder_notice(
        lost,
        1,
        Some(TeamFinderNotice {
            actor_text: "The team listing was removed.",
            peer_text: "The team listing was removed.",
            peers: Vec::new(),
            legacy: None,
        }),
    );
    drop(stream);
    lost.continuity.next_command_id = 2;
    let (id, receipt) = commands.lost_reply_receipt(&lost).ok_or("lost command")?;
    assert!(matches!(receipt, ReplyReceipt::TeamFinderLeader));
    assert!(matches!(
        commands.finish_lost_reply(&lost, id, receipt, false, &[]),
        Some((true, Some(_)))
    ));
    assert!(matches!(
        commands.finish_lost_reply(&lost, id, receipt, false, &[]),
        Some((false, None))
    ));
    Ok(())
}
