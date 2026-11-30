//! Replay the live Team Finder commands through the native panel entry points.
use super::harness_support::CapacityAssertions;
use super::{ApplicantProfile, DevClientSession, LeaderListing, TestResult, expect, tf};
use oteryn_dev_client::native_session::SessionEvent;
use oteryn_dev_client::{
    client_runtime::server_mechanic::ServerMechanicResponse,
    client_ui::{team_finder as members, team_finder_leader as leader},
};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::{character_info, premium_overview};

pub(super) const PUBLISHER_PREMIUM: (u32, u32, &[u8]) = (
    character_info::CAPABILITY_CHARACTER_INFO_V1,
    character_info::COMMAND_TYPE_CHARACTER_INFO,
    &[premium_overview::OPERATION],
);

pub(super) fn assert_publisher_premium(reply: &ServerMechanicResponse) -> TestResult {
    expect(
        reply.status == super::CommandStatus::Accepted,
        "publisher-premium-status",
        reply,
    )?;
    let overview = premium_overview::Overview::decode(&reply.payload)
        .ok_or("malformed S14b publisher Premium overview")?;
    expect(
        overview.state == premium_overview::State::Active && overview.valid_for_us > 0,
        "publisher-premium-current",
        overview,
    )
}
pub(super) fn assert_free_member(reply: &ServerMechanicResponse) -> TestResult {
    expect(
        reply.status == super::CommandStatus::Accepted,
        "member-entitlement-status",
        reply,
    )?;
    let overview = premium_overview::Overview::decode(&reply.payload)
        .ok_or("malformed S14b member Premium overview")?;
    expect(
        overview.state == premium_overview::State::None && overview.valid_for_us == 0,
        "member-free-account",
        overview,
    )
}

use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use sha2::{Digest, Sha256};
use std::time::Duration;

/// Publication must open the leader-owned private chat without a separate chat command.
fn publication_chat(event: &SessionEvent, before: u64) -> TestResult<Option<u16>> {
    let SessionEvent::ChatChannelList(delta) = event else {
        return Ok(None);
    };
    expect(
        delta.server_sequence > before,
        "team-finder-chat-fresh",
        delta,
    )?;
    let channel = delta
        .value
        .own_channel
        .ok_or("publication did not open leader chat")?;
    expect(
        (100..=9999).contains(&channel),
        "team-finder-chat-id",
        channel,
    )?;
    Ok(Some(channel))
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct CaptureBinding {
    session_id: [u8; 16],
    server_sha256: [u8; 32],
    commands_sha256: [u8; 32],
}

/// Owned by one live connection. A relog always constructs an empty capture.
pub(super) struct Client {
    pub(super) wire: DevClientSession,
    capture: oteryn_dev_client::WireCapture,
    joined_sequence: u64,
    capacity: Option<CapacityAssertions>,
}

type Item = (u32, u32, u32, u16);
type InventorySignature = (Option<Item>, Vec<Item>, Vec<(u8, Item)>);

impl Client {
    pub(super) async fn connect(clients: &super::SeamClients<'_>, tag: u8, index: usize) -> TestResult<Self> {
        let capture = oteryn_dev_client::WireCapture::default();
        let wire = super::connect_character_recording(clients, tag, index, Some(capture.clone())).await?;
        Ok(Self {
            joined_sequence: wire.last_server_sequence(),
            wire,
            capture,
            capacity: None,
        })
    }

    pub(super) fn set_capacity_baseline(&mut self, (total, carried): (u64, u64)) -> TestResult {
        let committed = InventoryCapacity {
            capacity: u32::try_from(total)?,
            free: u32::try_from(
                total
                    .checked_sub(carried)
                    .ok_or("S14b fixture exceeds capacity")?,
            )?,
        };
        self.capacity = Some(CapacityAssertions::new(
            self.wire.selected_capabilities(),
            committed,
            carried,
            self.joined_sequence + 1,
        )?);
        Ok(())
    }

    pub(super) fn inventory_signature(&self) -> TestResult<InventorySignature> {
        let inventory = self
            .wire
            .inventory()
            .ok_or("S14b inventory is unavailable")?;
        let item = |entry: &oteryn_dev_client::ItemEntry| {
            (
                entry.item_definition_ref.get(),
                entry.count.get(),
                entry.sub_type,
                entry.appearance_id,
            )
        };
        let mut equipment: Vec<_> = inventory
            .equipment
            .iter()
            .map(|entry| (entry.slot as u8, item(&entry.item)))
            .collect();
        let entries = inventory.entries.iter().map(item).collect();
        equipment.sort_unstable();
        Ok((
            inventory.main_backpack.as_ref().map(item),
            entries,
            equipment,
        ))
    }

    pub(super) async fn expect_notice(&mut self, expected: &str) -> TestResult {
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = until.saturating_duration_since(tokio::time::Instant::now());
            let events = self.wire.session_mut().wait_for_events(remaining).await?;
            if self.inspect_events(events, Some(expected))? {
                return Ok(());
            }
        }
    }

    pub(super) async fn expect_publication(&mut self, before: u64) -> TestResult {
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut opened = None;
        let mut noticed = false;
        while opened.is_none() || !noticed {
            let remaining = until.saturating_duration_since(tokio::time::Instant::now());
            let events = self
                .wire
                .session_mut()
                .wait_for_events(remaining)
                .await
                .map_err(|error| format!("S14b publication chat or notice missing: {error}"))?;
            for event in &events {
                if let Some(channel) = publication_chat(event, before)? {
                    expect(
                        opened.replace(channel).is_none(),
                        "duplicate-publication-chat",
                        event,
                    )?;
                    super::evidence(&format!(
                        "S14b_CHAT_OPEN session={:?} channel={channel} event={event:?}",
                        self.wire.join_snapshot().game_session_id
                    ));
                }
            }
            noticed |= self.inspect_events(events, (!noticed).then_some(super::UPDATED))?;
        }
        Ok(())
    }

    pub(super) fn check_events(&mut self) -> TestResult {
        let events = self.wire.session_mut().take_events();
        self.inspect_events(events, None)?;
        self.capacity
            .as_ref()
            .ok_or("S14b capacity baseline missing")?
            .require_admission_capacity()
    }

    fn inspect_events(
        &mut self,
        events: Vec<SessionEvent>,
        expected: Option<&str>,
    ) -> TestResult<bool> {
        let mut found = false;
        for event in events {
            match event {
                SessionEvent::ServerMessage(notice) => {
                    expect(
                        !found
                            && matches!(&notice.value, ServerMessage::StatusText(text)
                            if expected == Some(text.as_str())),
                        "team-finder-notice",
                        &notice,
                    )?;
                    super::evidence(&format!(
                        "S14b_NOTICE session={:?} server_sequence={} text={:?}",
                        self.wire.join_snapshot().game_session_id,
                        notice.server_sequence,
                        notice.value,
                    ));
                    found = true;
                }
                SessionEvent::InventoryCapacity(delta) => {
                    self.capacity
                        .as_mut()
                        .ok_or("S14b capacity baseline missing")?
                        .observe_capacity(delta.value, delta.server_sequence, &mut None)?;
                }
                SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::PlayerTrade(_)
                | SessionEvent::PartyIcons(_) => {
                    return Err(
                        format!("step=unexpected-collateral-event;observed={event:?}").into(),
                    );
                }
                _ => {}
            }
        }
        Ok(found)
    }

    pub(super) async fn record(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: Vec<u8>,
    ) -> TestResult<ServerMechanicResponse> {
        let reply = self
            .wire
            .session_mut()
            .gated_command(capability, command_type, &payload)
            .await?;
        if reply.status != super::CommandStatus::Accepted {
            super::evidence(&format!(
                "S14b_REFUSAL session={:?} command_type={command_type} command_id={} server_sequence={} status={:?} payload={:?}",
                self.wire.join_snapshot().game_session_id,
                reply.command_id,
                reply.server_sequence,
                reply.status,
                reply.payload,
            ));
        }
        Ok(reply)
    }

    pub(super) async fn write_capture(
        self,
        directory: &std::path::Path,
        index: usize,
    ) -> TestResult<CaptureBinding> {
        let session_id = *self.wire.join_snapshot().game_session_id.as_bytes();
        drop(self.wire);
        let (server, commands) = self.capture.finish().await?;
        let binding = CaptureBinding {
            session_id,
            server_sha256: Sha256::digest(&server).into(),
            commands_sha256: Sha256::digest(&commands).into(),
        };
        std::fs::write(directory.join(format!("{index}.server.bin")), server)?;
        std::fs::write(directory.join(format!("{index}.commands.bin")), commands)?;
        Ok(binding)
    }
}

#[derive(Clone, Copy)]
enum Step {
    FreeMember,
    Browse(Option<tf::MemberStatus>),
    Applicants(Option<bool>),
    Publish,
    Request,
    Cancel,
    Remove,
}

const SESSIONS: [&[Step]; 5] = {
    use Step::*;
    use tf::MemberStatus::{None as Available, Pending};
    [
        &[
            Applicants(None),
            Publish,
            Applicants(Some(false)),
            Applicants(Some(true)),
            Applicants(Some(true)),
            Applicants(Some(false)),
            Applicants(Some(false)),
            Remove,
            Applicants(None),
        ],
        &[
            FreeMember,
            Browse(None),
            Browse(Some(Available)),
            Request,
            Browse(Some(Pending)),
        ],
        &[
            FreeMember,
            Browse(Some(Pending)),
            Cancel,
            Browse(Some(Available)),
        ],
        &[
            FreeMember,
            Browse(Some(Available)),
            Browse(None),
            Browse(None),
        ],
        &[Applicants(None)],
    ]
};

async fn drive(
    session: &mut super::harness_support::ReplaySession<'_, '_>,
    steps: &[Step],
    notices: &[&str],
    leader_profile: ApplicantProfile<'_>,
    member_profile: ApplicantProfile<'_>,
    listing: LeaderListing,
) -> TestResult {
    let mut members_panel = members::Panel {
        selected: session
            .selected_capabilities()
            .contains(&tf::CAPABILITY_TEAM_FINDER_MEMBERS_V1),
        ..Default::default()
    };
    let mut leader_panel = leader::Panel {
        selected: session
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::team_finder::CAPABILITY_TEAM_FINDER_LEADER_V1),
        ..Default::default()
    };
    let mut received_notices = Vec::new();
    for &step in steps {
        let command = match step {
            Step::FreeMember => {
                let (capability, command, payload) = PUBLISHER_PREMIUM;
                let proof = session.gated_command(capability, command, payload).await?;
                assert_free_member(&proof)?;
                continue;
            }
            Step::Browse(_) => members::query(&mut members_panel, false, false),
            Step::Applicants(_) => members::query(&mut members_panel, true, false),
            Step::Request | Step::Cancel => {
                expect(
                    members_panel.visible_names().len() == 1,
                    "replay-select",
                    &members_panel,
                )?;
                members::apply_selected(&mut members_panel, matches!(step, Step::Cancel))
            }
            Step::Publish => {
                let (capability, command, payload) = PUBLISHER_PREMIUM;
                let proof = session.gated_command(capability, command, payload).await?;
                assert_publisher_premium(&proof)?;
                leader::protocol::request(&mut leader_panel, Some(listing))
            }
            Step::Remove => leader::protocol::request(&mut leader_panel, None),
        }
        .ok_or("production Team Finder panel did not dispatch")?;
        let before = session.last_server_sequence();
        let reply = session
            .gated_command(command.capability, command.command_type, &command.payload)
            .await?;
        expect(
            reply.status == super::CommandStatus::Accepted,
            "replay-command",
            &reply,
        )?;
        match step {
            Step::FreeMember => return Err("free proof dispatched as a mechanic".into()),
            Step::Browse(status) => {
                expect(
                    members::apply_result(&mut members_panel, &reply),
                    "replay-browse",
                    &members_panel,
                )?;
                let result = members_panel
                    .result
                    .clone()
                    .ok_or("missing rendered browse page")?;
                let row = super::unique_listing(result, leader_profile.name)?;
                expect(
                    row.as_ref()
                        .map(|row| (row.listing, row.occupied_slots, row.status))
                        == status.map(|status| (listing, 2, status)),
                    "replay-browse-exact",
                    &row,
                )?;
                let labels = members_panel.desktop_row_labels();
                let expected: Vec<_> = status
                    .into_iter()
                    .map(|status| {
                        format!(
                            "> {} — 3–4321; 5 free; Boss(1); {status:?}",
                            leader_profile.name
                        )
                    })
                    .collect();
                expect(labels == expected, "replay-desktop-browse", labels)?;
            }
            Step::Applicants(pending) => {
                expect(
                    members::apply_result(&mut members_panel, &reply),
                    "replay-applicants",
                    &members_panel,
                )?;
                let want = pending.map(|_| listing);
                let applicant = pending.filter(|pending| *pending).map(|_| member_profile);
                expect(
                    members_panel.result.as_ref().is_some_and(|result| {
                        super::exact_applicants(result, leader_profile, want, applicant)
                    }),
                    "replay-applicants-exact",
                    &members_panel,
                )?;
                let mut expected = Vec::new();
                if let Some(pending) = pending {
                    expected.push(format!("> {} — level 625; Accepted", leader_profile.name));
                    if pending {
                        expected.push(format!("{} — level 20; Pending", member_profile.name));
                    }
                }
                let labels = members_panel.desktop_row_labels();
                expect(labels == expected, "replay-desktop-applicants", labels)?;
            }
            Step::Request | Step::Cancel => {
                let page = members::apply_result(&mut members_panel, &reply);
                expect(
                    members_panel.desktop_row_labels().is_empty(),
                    "replay-desktop-stale-rows",
                    &members_panel,
                )?;
                let rendered = members::panel_text(&members_panel);
                expect(
                    rendered
                        == "Social — Join team\r\nDecision confirmed; refresh to see current membership",
                    "replay-member-render",
                    &rendered,
                )?;
                expect(
                    !page
                        && reply.payload.is_empty()
                        && members_panel.result.is_none()
                        && members_panel.pending.is_none(),
                    "replay-member",
                    &members_panel,
                )?;
            }
            Step::Publish | Step::Remove => {
                leader::protocol::apply_result(&mut leader_panel, &reply);
                let confirmed = matches!(step, Step::Publish).then_some(listing);
                let detail = if confirmed.is_some() {
                    format!(
                        "Level 3–4321; vocations 63; 7 slots, 5 initially free\r\nTarget: Boss(1); start: {}; include party members: no",
                        listing.timestamp,
                    )
                } else {
                    "No advertisement confirmed in this session.".to_owned()
                };
                let rendered = leader::view::panel_text(&leader_panel);
                expect(
                    rendered
                        == format!(
                            "Assemble team — Your advertisement\r\nAdvertisement confirmed\r\n{detail}"
                        ),
                    "replay-leader-render",
                    &rendered,
                )?;
                expect(
                    !leader_panel.pending
                        && reply.payload.is_empty()
                        && leader_panel.confirmed == confirmed,
                    "replay-leader",
                    &leader_panel,
                )?;
            }
        }
        let mut events = session.take_events();
        let mut opened = false;
        let mut noticed = false;
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            for event in events {
                if matches!(step, Step::Publish) && publication_chat(&event, before)?.is_some() {
                    expect(!opened, "replay-duplicate-publication-chat", &event)?;
                    opened = true;
                }
                if let SessionEvent::ServerMessage(notice) = event {
                    noticed |= matches!(&notice.value, ServerMessage::StatusText(text) if text == super::UPDATED);
                    received_notices.push(notice.value);
                }
            }
            if !matches!(step, Step::Publish) || (opened && noticed) {
                break;
            }
            events = session
                .wait_for_events(until.saturating_duration_since(tokio::time::Instant::now()))
                .await?;
        }
    }
    let logout = session.logout().await?;
    session.drain_through_logout(logout).await?;
    received_notices.extend(session.take_events().into_iter().filter_map(|event| {
        if let SessionEvent::ServerMessage(notice) = event {
            Some(notice.value)
        } else {
            None
        }
    }));
    let expected_notices: Vec<_> = notices
        .iter()
        .map(|text| ServerMessage::StatusText((*text).to_owned()))
        .collect();
    expect(
        received_notices == expected_notices,
        "replay-notices",
        received_notices,
    )?;
    expect(
        session.take_duplicate_outcomes().is_empty(),
        "replay-logout",
        logout,
    )
}

#[test]
#[ignore = "Requires the fresh live S14b capture from the same node-boot invocation"]
fn replay_s14b_team_finder() -> TestResult {
    use oteryn_dev_client::native_session::Admission;
    type Profile = (String, u16, u8);
    type Metadata = (
        [u8; 16],
        [u8; 16],
        Profile,
        Profile,
        u32,
        [CaptureBinding; 5],
    );
    let directory = std::path::PathBuf::from(
        std::env::var_os("S14B_CAPTURE_DIR").ok_or("missing S14B_CAPTURE_DIR")?,
    );
    let (leader_id, member_id, leader, member, timestamp, bindings): Metadata =
        serde_json::from_slice(&std::fs::read(directory.join("profiles.json"))?)?;
    let leader = ApplicantProfile {
        name: &leader.0,
        level: leader.1,
        vocation: leader.2,
    };
    let member = ApplicantProfile {
        name: &member.0,
        level: member.1,
        vocation: member.2,
    };
    let listing = super::leader_listing(timestamp);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            use super::{
                CANCEL_LEADER, CANCEL_MEMBER, REMOVED, REQUEST_LEADER, REQUEST_MEMBER, UPDATED,
            };
            let notices: [&[&str]; 5] = [
                &[UPDATED, REQUEST_LEADER, CANCEL_LEADER, REMOVED],
                &[REQUEST_MEMBER],
                &[CANCEL_MEMBER],
                &[],
                &[],
            ];
            let mut sessions = std::collections::HashSet::new();
            for (index, (steps, binding)) in SESSIONS.into_iter().zip(bindings).enumerate() {
                let server = std::fs::read(directory.join(format!("{index}.server.bin")))?;
                let commands = std::fs::read(directory.join(format!("{index}.commands.bin")))?;
                expect(
                    <[u8; 32]>::from(Sha256::digest(&server)) == binding.server_sha256
                        && <[u8; 32]>::from(Sha256::digest(&commands)) == binding.commands_sha256
                        && sessions.insert(binding.session_id),
                    "replay-capture-binding",
                    index,
                )?;
                let id = if matches!(index, 0 | 4) {
                    leader_id
                } else {
                    member_id
                };
                super::harness_support::replay_production_path(
                    &server,
                    &commands,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: oteryn_protocol_oteryn::CharacterId::decode(&id)?,
                        admission_material: b"offline replay",
                        client_build_id: "oteryn-dev-client/world-qualification",
                        supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                        deadline: Duration::from_secs(5),
                    },
                    async |session| {
                        expect(
                            session.join_snapshot().game_session_id.as_bytes()
                                == &binding.session_id,
                            "replay-session-binding",
                            index,
                        )?;
                        drive(session, steps, notices[index], leader, member, listing).await
                    },
                )
                .await?;
            }
            Ok(())
        })
}

#[test]
fn publisher_requires_current_premium_proof() -> TestResult {
    use premium_overview::State;
    for (state, expires_at_us, valid_for_us, eligible) in [
        (State::None, None, 0, false),
        (State::Active, Some(100), 0, false),
        (State::Active, Some(100), 10, true),
    ] {
        let payload = premium_overview::Overview {
            state,
            authority_revision: 1,
            observed_at_us: 5,
            expires_at_us,
            valid_for_us,
            features: vec![],
        }
        .encode()
        .ok_or("invalid Premium test case")?;
        let reply = ServerMechanicResponse {
            command_id: 1,
            status: super::CommandStatus::Accepted,
            server_sequence: 2,
            payload,
        };
        expect(
            assert_publisher_premium(&reply).is_ok() == eligible,
            "publisher-premium-regression",
            state,
        )?;
    }
    Ok(())
}
