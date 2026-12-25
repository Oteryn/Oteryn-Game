use super::*;
use crate::gameplay_transport::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::{
    channel_list, decode_snapshot_body, decode_snapshot_chunk_framing, presentation, pvp_expert,
    server_save_countdown, tutorial_notices,
};
use std::collections::BTreeSet;
use std::time::Duration;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn id(n: u8) -> [u8; 16] {
    [n, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, n]
}

/// What the client cannot do without after a login; it refuses the join on the first gap.
const LOGIN_DOMAINS: [u32; 9] = [
    STATE_DOMAIN_ACTOR_COMBAT_STATE,
    STATE_DOMAIN_WORLD_CLOCK,
    channel_list::STATE_DOMAIN_CHANNEL_LIST,
    pvp_expert::STATE_DOMAIN_EXPERT_FIGHT_MODES,
    presentation::STATE_DOMAIN_ITEM_EFFECTS,
    presentation::STATE_DOMAIN_AMBIENT_SOUND,
    server_save_countdown::STATE_DOMAIN_SERVER_SAVE_COUNTDOWN,
    tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
    103,
];

#[derive(Default)]
struct HouseAuthority {
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
}

impl FreshAdmissionAuthority for HouseAuthority {
    async fn admit(
        &self,
        _attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn house_scope_ack(
        &self,
        _admitted: AdmittedSession,
    ) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    fn channel_list(&self) -> Option<Vec<u8>> {
        Some(vec![1])
    }

    async fn observe_combat_state(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> Option<ActorCombatState> {
        Some(ActorCombatState {
            target: None,
            modes: oteryn_protocol_oteryn::attack::FightModes::DEFAULT,
            in_fight: false,
        })
    }

    fn server_messages_joined(&self, _admitted: AdmittedSession) -> bool {
        true
    }
}

/// Domain ids and revisions of the first House snapshot.
async fn house_snapshot(login: bool) -> TestResult<Vec<(u32, u64)>> {
    let authority = HouseAuthority::default();
    let world_id = WorldId::decode(&id(1))?;
    let channel_id = ChannelId::decode(&id(2))?;
    let ids = [
        CAPABILITY_WORLD_LIGHT_V1,
        17,
        83,
        86,
        87,
        290,
        291,
        presentation::CAPABILITY_ITEM_EFFECTS_V1,
        presentation::CAPABILITY_AMBIENT_SOUND_V1,
        server_save_countdown::CAPABILITY_SERVER_SAVE_COUNTDOWN_V1,
        tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    ];
    let offered = ids.map(|id| OfferedCapability { id, requires: &[] });
    let admitted = AdmittedSession {
        game_session_id: GameSessionId::decode(&id(3))?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        item_fence: None,
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(&offered, &ids)
                .ok_or("House capability selection")?,
            ..SessionContinuity::FRESH
        },
    };
    authority.commands.admit(admitted.game_session_id);
    let policy = LivenessPolicy {
        interval: Duration::from_secs(3_600),
        missed_limit: 3,
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 16);
    let serving = async {
        let mut integrity = integrity::Integrity::default();
        let mut server_messages = if login {
            None
        } else {
            ServerMessageConnection::join(&authority, admitted)
        };
        serve(
            &mut server,
            admitted,
            &authority,
            &authority,
            &mut server_messages,
            Join {
                policy,
                integrity: &mut integrity,
                require_session_binding: false,
                deadline: None,
                repaired_io: None,
                liveness: &mut Liveness::new(policy),
            },
        )
        .await
    };
    let reading = async {
        let mut domains = Vec::new();
        loop {
            let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, body) = decode_snapshot_chunk_framing(envelope.payload())?;
                    for domain in decode_snapshot_body(body)? {
                        domains.push((domain.domain_id, domain.revision));
                    }
                }
                MessageType::SnapshotCommit => return TestResult::Ok(domains),
                _ => {}
            }
        }
    };
    tokio::select! {
        biased;
        domains = reading => domains,
        end = serving => Err(format!("House connection ended before its snapshot: {end:?}").into()),
    }
}

#[test]
fn a_login_into_a_house_sends_every_selected_domain_and_a_handoff_does_not() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let login = house_snapshot(true).await.map_err(|e| e.to_string())?;
                    let ids = login.iter().map(|sent| sent.0).collect::<BTreeSet<_>>();
                    assert_eq!(ids.len(), login.len(), "a domain is sent once");
                    for domain in LOGIN_DOMAINS {
                        assert!(ids.contains(&domain), "domain {domain} is missing");
                    }
                    let expert = login
                        .iter()
                        .find(|sent| sent.0 == pvp_expert::STATE_DOMAIN_EXPERT_FIGHT_MODES);
                    assert!(expert.is_some_and(|sent| sent.1 != 0));

                    let handoff = house_snapshot(false).await.map_err(|e| e.to_string())?;
                    for domain in LOGIN_DOMAINS {
                        assert!(
                            handoff.iter().all(|sent| sent.0 != domain),
                            "the client already holds domain {domain}"
                        );
                    }
                    Ok::<(), String>(())
                })
        })?
        .join()
        .map_err(|_| "House login scenario panicked")??;
    Ok(())
}
