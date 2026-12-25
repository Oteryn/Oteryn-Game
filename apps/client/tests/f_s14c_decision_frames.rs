use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{
    self as wire,
    party::{self, PartyDisposition, PartyEntry, PartyResult},
    team_finder::{LeaderListing, TeamTarget},
    team_finder_members::{
        self as team, Applicant, BrowseListing, LeaderAction, MemberStatus, TeamFinderQuery,
        TeamFinderResult,
    },
    zones_nologout::{
        STATE_DOMAIN_SERVER_MESSAGES, ServerMessage, ServerMessageCategory, ServerNotification,
        encode_server_notification,
    },
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::{io::DuplexStream, task::JoinHandle};

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const LISTING: LeaderListing = LeaderListing {
    min_level: 10,
    max_level: 100,
    vocation_mask: 15,
    slots: 2,
    free_slots: 2,
    party_members_join: false,
    timestamp: 0,
    target: TeamTarget::Boss(1),
};
const APPLICANT: u64 = 9;

async fn admit(
    client: DuplexStream,
    server: &mut DuplexStream,
    identity: u8,
) -> Result<Session<DuplexStream>, Error> {
    const CAPS: &[u32] = &[6, 7, 21, 42, 92, 200, 232, 575];
    let (accepted, session) = tokio::join!(
        accept_peer(server, identity, CAPS),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(identity))?,
                admission_material: b"team-finder-decisions",
                client_build_id: "s14c-decision-frames",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
    );
    accepted?;
    Ok(session?)
}

async fn accept_peer(
    server: &mut DuplexStream,
    identity: u8,
    capabilities: &[u32],
) -> Result<(), Error> {
    use wire::world_spatial_entities as entities;
    let bootstrap = read_frame(server).await?;
    assert_eq!(
        wire::decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        capabilities
    );
    let own = id(identity);
    write_frame(
        server,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&own)?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: capabilities,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let spatial =
        entities::encode_world_spatial_entities_snapshot(&entities::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity: own,
            entities: vec![entities::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: entities::EntityKind::Player,
                entity: entities::EntityRef {
                    identity: own,
                    generation: 1,
                },
                position,
                detail: entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            }],
        })
        .map_err(debug)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                revision: 1,
                snapshot_type: 1,
                payload: wire::zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
            },
        ],
    )? {
        write_frame(server, &frame).await?;
    }
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

struct Peer {
    link: PlayLink,
    view: PlayView,
    server: DuplexStream,
    task: JoinHandle<()>,
    sequence: u64,
    notice_revision: u64,
}

impl Peer {
    async fn connect(identity: u8) -> Result<Self, Error> {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let session = admit(client, &mut server, identity).await?;
        let view = PlayView::from_join(session.join_snapshot())?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));
        wait(|| link.discovery_panel().teams.selected).await?;
        Ok(Self {
            link,
            view,
            server,
            task,
            sequence: 1,
            notice_revision: 1,
        })
    }

    async fn reply(&mut self, kind: u32, request: &[u8], result: &[u8]) -> Result<(), Error> {
        let frame = tokio::time::timeout(DEADLINE, read_frame(&mut self.server)).await??;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let command = envelope.client_command(1)?;
        assert_eq!((command.command_type, command.payload), (kind, request));
        self.sequence += 1;
        let result = wire::encode_command_result(
            1,
            self.sequence,
            command.command_id,
            wire::CommandStatus::Accepted,
            result,
        )?;
        write_frame(&mut self.server, &result).await?;
        Ok(())
    }

    async fn page(&mut self, applicants: bool, page: TeamFinderResult) -> Result<(), Error> {
        assert!(self.link.team_finder_browse(applicants, false));
        let query = if applicants {
            TeamFinderQuery::Applicants { after: None }
        } else {
            TeamFinderQuery::Browse { after: None }
        };
        self.reply(
            team::COMMAND_TYPE_TEAM_FINDER_QUERY,
            &team::encode_query(query).map_err(debug)?,
            &team::encode_result(&page).map_err(debug)?,
        )
        .await?;
        wait(|| self.link.discovery_panel().teams.result.is_some()).await?;
        assert_eq!(self.link.discovery_panel().teams.result, Some(page));
        Ok(())
    }

    async fn notice(&mut self, text: &str) -> Result<(), Error> {
        let notice = ServerMessage::StatusText(text.into());
        let payload = encode_server_notification(&ServerNotification {
            category: ServerMessageCategory::TeamFinder,
            message: notice.clone(),
        })
        .map_err(debug)?;
        self.sequence += 1;
        let frame = wire::encode_state_delta(
            1,
            self.sequence,
            STATE_DOMAIN_SERVER_MESSAGES,
            self.notice_revision,
            self.notice_revision + 1,
            1,
            &payload,
        )?;
        self.notice_revision += 1;
        write_frame(&mut self.server, &frame).await?;
        tokio::time::timeout(DEADLINE, async {
            loop {
                self.view.tick(&self.link).map_err(debug)?;
                if self.view.server_messages().last().is_some_and(|delta| {
                    delta.server_sequence == self.sequence && delta.value == notice
                }) {
                    return Ok::<_, Error>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        Ok(())
    }

    async fn close(self) -> Result<(), Error> {
        drop(self.link);
        tokio::time::timeout(DEADLINE, self.task).await??;
        Ok(())
    }
}

fn debug(error: impl std::fmt::Debug) -> Error {
    format!("{error:?}").into()
}

async fn wait(mut ready: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !ready() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

fn applicant_page(status: MemberStatus, occupied_slots: u16) -> TeamFinderResult {
    TeamFinderResult::Applicants {
        listing: Some(LISTING),
        occupied_slots,
        members: vec![
            Applicant {
                handle: 8,
                name: "Leader".into(),
                level: 30,
                vocation: 1,
                status: MemberStatus::Accepted,
            },
            Applicant {
                handle: APPLICANT,
                name: "Applicant".into(),
                level: 20,
                vocation: 2,
                status,
            },
        ],
        next: None,
    }
}

#[test]
fn decision_frames_refresh_both_peers_and_accept_surfaces_the_party_invitation() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let mut leader = Peer::connect(8).await?;
                    let mut applicant = Peer::connect(9).await?;
                    leader
                        .page(true, applicant_page(MemberStatus::Pending, 0))
                        .await?;
                    for (decision, action, status, notice) in [
                        (
                            2,
                            LeaderAction::Invite { member: APPLICANT },
                            MemberStatus::Invited,
                            "You are invited to a new team.",
                        ),
                        (
                            4,
                            LeaderAction::Deny { member: APPLICANT },
                            MemberStatus::Denied,
                            "Your team finder request was denied.",
                        ),
                        (
                            3,
                            LeaderAction::Accept { member: APPLICANT },
                            MemberStatus::Accepted,
                            "Your team finder request was accepted.",
                        ),
                    ] {
                        leader.link.team_finder_select(1);
                        assert!(leader.link.team_finder_decide(decision));
                        leader
                            .reply(
                                team::COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                                &team::encode_leader_action(action).map_err(debug)?,
                                &[],
                            )
                            .await?;
                        wait(|| leader.link.discovery_panel().teams.pending.is_none()).await?;
                        assert!(leader.link.discovery_panel().teams.result.is_none());
                        leader.notice("The team application was updated.").await?;
                        applicant.notice(notice).await?;

                        let occupied = u16::from(status == MemberStatus::Accepted);
                        leader.page(true, applicant_page(status, occupied)).await?;
                        applicant
                            .page(
                                false,
                                TeamFinderResult::Browse {
                                    listings: vec![BrowseListing {
                                        leader_handle: 5,
                                        name: "Leader".into(),
                                        listing: LISTING,
                                        occupied_slots: occupied,
                                        status,
                                    }],
                                    next: None,
                                },
                            )
                            .await?;
                        let panel = applicant.link.discovery_panel();
                        let remaining = LISTING.slots - occupied;
                        assert!(
                            oteryn_client_ui::team_finder::panel_text(&panel.teams)
                                .contains(&format!("{remaining} free"))
                        );

                        let party = PartyResult {
                            disposition: PartyDisposition::Ok,
                            shared_xp_enabled: false,
                            members: vec![],
                            invitations: if status == MemberStatus::Accepted {
                                vec![PartyEntry {
                                    handle: 22,
                                    name: "Leader".into(),
                                    leader: false,
                                    expires_at: 1_800_000_000,
                                    list: vec![],
                                    party_spell_remaining_ms: None,
                                    channel: None,
                                }]
                            } else {
                                vec![]
                            },
                        };
                        applicant
                            .link
                            .party_request(oteryn_client_ui::party::Intent::Refresh);
                        applicant
                            .reply(
                                party::COMMAND_TYPE_PARTY_QUERY,
                                &[],
                                &party::encode_party_result(&party).map_err(debug)?,
                            )
                            .await?;
                        wait(|| {
                            applicant.link.party_panel().state.as_ref() == Some(&party)
                                && applicant.link.party_panel().pending.is_none()
                        })
                        .await?;
                        assert_eq!(applicant.link.party_panel().state, Some(party));
                    }
                    leader.close().await?;
                    applicant.close().await
                })
        })?
        .join()
        .map_err(|_| "S14c client fixture thread panicked")?
}

#[test]
fn a_team_finder_notice_reads_the_open_list_again() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let mut leader = Peer::connect(8).await?;
                    leader.link.discovery_open(232);
                    leader
                        .page(true, applicant_page(MemberStatus::Pending, 0))
                        .await?;
                    leader.link.team_finder_select(1);
                    leader.notice("The team application was updated.").await?;
                    let page = applicant_page(MemberStatus::Invited, 0);
                    leader
                        .reply(
                            team::COMMAND_TYPE_TEAM_FINDER_QUERY,
                            &team::encode_query(TeamFinderQuery::Applicants { after: None })
                                .map_err(debug)?,
                            &team::encode_result(&page).map_err(debug)?,
                        )
                        .await?;
                    wait(|| leader.link.discovery_panel().teams.result.as_ref() == Some(&page))
                        .await?;
                    let panel = leader.link.discovery_panel().teams;
                    assert_eq!((panel.selected_row, panel.handle()), (1, Some(APPLICANT)));
                    leader.close().await
                })
        })?
        .join()
        .map_err(|_| "Team Finder notice fixture thread panicked")?
}
