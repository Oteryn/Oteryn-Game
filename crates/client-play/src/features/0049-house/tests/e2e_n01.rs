//! N01 replay: a captured house-owner guest-list update and its stale refusal, applied through the
//! production apps/client house path (`house_request` -> `prepare` -> `properties_result` ->
//! client-ui `Panel::apply`). The server-side decoder checks the request the client builds.
use crate::play::{mailbox::lock, play_channel};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_protocol_oteryn::house as wire;

const TOWN: &str = "oteryn:content.area.city.thais";

struct Capture {
    world: [u8; 16],
    house: String,
    member: [u8; 16],
    page: Vec<u8>,
    request: Option<Vec<u8>>,
    acl: Vec<u8>,
    stale: Vec<u8>,
    page_acl_revision: u64,
    acl_revision: u64,
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .filter_map(|at| u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok())
        .collect()
}

fn id(text: &str) -> Result<[u8; 16], Box<dyn std::error::Error>> {
    hex(text)
        .try_into()
        .map_err(|_| "capture id is not 16 bytes".into())
}

fn text(hex: &[u8]) -> String {
    hex.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn summary(house: &str, acl_revision: u64) -> wire::HouseSummary {
    wire::HouseSummary {
        details: None,
        house: house.into(),
        kind: wire::HouseKind::PrivateHouse,
        state: 1,
        rent: 1_000,
        revision: 4,
        acl_revision,
        owned: true,
        move_out_ms: None,
        price: 50_000,
        ends_ms: None,
        own_maximum: Some(50_000),
    }
}

fn load() -> Result<Capture, Box<dyn std::error::Error>> {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let root = std::path::Path::new(&root);
        let expected = std::fs::read_to_string(root.join("n01-expected.txt"))?;
        let value = |key: &str| -> Result<&str, Box<dyn std::error::Error>> {
            expected
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{key}=")))
                .ok_or_else(|| format!("n01-expected.txt lacks {key}").into())
        };
        return Ok(Capture {
            world: id(value("world")?)?,
            house: value("house")?.into(),
            member: id(value("member")?)?,
            page: std::fs::read(root.join("n01-page.bin"))?,
            request: Some(std::fs::read(root.join("n01-acl-request.bin"))?),
            acl: std::fs::read(root.join("n01-acl.bin"))?,
            stale: std::fs::read(root.join("n01-stale.bin"))?,
            page_acl_revision: value("page_acl_revision")?.parse()?,
            acl_revision: value("acl_revision")?.parse()?,
        });
    }
    let house = "oteryn:house.thais.test_row";
    Ok(Capture {
        world: [0x01, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1],
        house: house.into(),
        member: [0x02, 2, 2, 2, 2, 2, 0x72, 2, 0x82, 2, 2, 2, 2, 2, 2, 2],
        page: wire::encode_house_page(&[summary(house, 3)], None, true)
            .map_err(|error| format!("{error:?}"))?,
        request: None,
        acl: wire::encode_house_result(wire::HouseDisposition::Ok, 4),
        stale: wire::encode_house_result(wire::HouseDisposition::Conflict, 4),
        page_acl_revision: 3,
        acl_revision: 4,
    })
}

fn reply(payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: payload.to_vec(),
    }
}

#[test]
fn e2e_n01_house_owner_guest_update_and_stale_refusal() -> Result<(), Box<dyn std::error::Error>> {
    let capture = load()?;
    let (link, mut receiver, outbox) = play_channel();
    lock(&link.mailbox).properties.house.initialize(true);
    link.house_world(&text(&capture.world));
    link.house_edit(1, TOWN.into());
    link.house_request(0);
    let Some(query) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("catalogue query was not enqueued".into());
    };
    assert_eq!((query.capability, query.kind), (49, 57));
    outbox.properties_result(&query, &reply(&capture.page));
    let panel = link.house_panel();
    let position = panel
        .model
        .page
        .rows
        .iter()
        .position(|row| row.house == capture.house)
        .ok_or("captured house is not in the client page")?;
    let row = &panel.model.page.rows[position];
    assert!(row.owned);
    assert_eq!(row.acl_revision, capture.page_acl_revision);
    assert_eq!(panel.model.feedback, "House updated");

    let member = text(&capture.member);
    link.house_edit(2, (position + 1).to_string());
    link.house_edit(4, member);
    link.house_edit(6, "CONFIRM".into());
    link.house_request(3);
    let Some(command) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("guest update was not enqueued".into());
    };
    assert_eq!((command.capability, command.kind), (49, 56));
    if let Some(request) = &capture.request {
        assert_eq!(
            &command.payload, request,
            "client request differs from the accepted one"
        );
    }
    assert_eq!(
        wire::decode_house_intent(&command.payload).map_err(|error| format!("{error:?}"))?,
        wire::HouseIntent {
            world: capture.world,
            house: capture.house.clone(),
            action: wire::HouseAction::Acl {
                names: Vec::new(),
                subowners: false,
                revision: capture.page_acl_revision,
                members: vec![capture.member],
            },
        }
    );
    outbox.properties_result(&command, &reply(&capture.acl));
    let panel = link.house_panel();
    assert!(panel.model.pending.is_none());
    assert_eq!(panel.model.feedback, "House updated");
    assert_eq!(
        panel.model.page.rows[position].acl_revision,
        capture.acl_revision
    );
    assert!(capture.acl_revision > capture.page_acl_revision);

    // The stale refusal (disposition 3) answers a resend of the update and changes nothing.
    link.house_edit(6, "CONFIRM".into());
    link.house_request(3);
    let Some(resend) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("second guest update was not enqueued".into());
    };
    outbox.properties_result(&resend, &reply(&capture.stale));
    let panel = link.house_panel();
    assert!(panel.model.pending.is_none());
    assert_eq!(
        panel.model.feedback,
        "The server refused the action: catalogue changed; refresh before retrying"
    );
    assert_eq!(
        panel.model.page.rows[position].acl_revision,
        capture.acl_revision
    );
    Ok(())
}

#[test]
fn guildhall_bid_dispositions_reach_player_feedback() -> Result<(), Box<dyn std::error::Error>> {
    use wire::HouseDisposition as D;
    let (link, mut receiver, outbox) = play_channel();
    lock(&link.mailbox).properties.house.initialize(true);
    link.house_world(&text(&WORLD));
    link.house_edit(1, TOWN.into());
    let row = wire::HouseSummary {
        kind: wire::HouseKind::Guildhall,
        owned: false,
        ..summary(HOUSE, 3)
    };
    link.house_request(0);
    let Some(query) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("catalogue query was not enqueued".into());
    };
    let page = wire::encode_house_page(&[row], None, true).map_err(|error| format!("{error:?}"))?;
    outbox.properties_result(&query, &reply(&page));

    link.house_edit(2, "1".into());
    link.house_edit(3, "60000".into());
    for (disposition, expected) in [
        (D::NotGuildLeader, "only the guild leader can bid"),
        (D::GuildInactive, "guild is inactive"),
        (D::GuildAlreadyHasHall, "guild already owns a guildhall"),
        (
            D::GuildAlreadyBidding,
            "guild is already bidding on a guildhall",
        ),
        (D::StaleLeader, "guild leadership changed"),
        (D::NoChange, "No changes were made"),
    ] {
        link.house_edit(6, "CONFIRM".into());
        link.house_request(2);
        let Some(bid) = outbox.fixture_feature_command(receiver.try_recv()?) else {
            return Err("guildhall bid was not enqueued".into());
        };
        outbox.properties_result(&bid, &reply(&wire::encode_house_result(disposition, 0)));
        let panel = link.house_panel();
        assert!(panel.model.pending.is_none());
        assert!(
            panel.model.feedback.contains(expected),
            "{disposition:?}: {}",
            panel.model.feedback
        );
    }
    Ok(())
}

type WireError = Box<dyn std::error::Error + Send + Sync>;

const WORLD: [u8; 16] = [2, 2, 2, 2, 2, 2, 0x70, 2, 0x80, 2, 2, 2, 2, 2, 2, 2];
const HOUSE: &str = "oteryn:house.thais.test_row";

async fn serve_admission(
    peer: &mut tokio::io::DuplexStream,
    capabilities: &[u32],
) -> Result<(), WireError> {
    use oteryn_session::test_support::wire as session_wire;
    use oteryn_session::{read_frame, write_frame};
    read_frame(peer).await?;
    write_frame(
        peer,
        &session_wire::encode_server_accepted(&session_wire::ServerAcceptedValue {
            game_session_id: session_wire::GameSessionId::decode(&WORLD)?,
            world_id: session_wire::WorldId::decode(&WORLD)?,
            channel_id: session_wire::ChannelId::decode(&WORLD)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: capabilities,
        })?,
    )
    .await?;
    let spatial = session_wire::world_spatial::encode_world_spatial(
        &session_wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: session_wire::world_spatial::ActorPosition {
                x: 100,
                y: 0,
                floor: 0,
            },
        },
    );
    let overlay = session_wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        session_wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        session_wire::DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
    ];
    for frame in session_wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

type HouseSession = (crate::play::PlayLink, tokio::io::DuplexStream);
async fn house_session(capabilities: &[u32]) -> Result<HouseSession, WireError> {
    use oteryn_session::{Admission, Session, test_support::wire::CharacterId};
    let (client, mut peer) = tokio::io::duplex(256 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&WORLD)?,
                admission_material: b"grant",
                client_build_id: "house-gap-test",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: std::time::Duration::from_secs(3),
            }
        ),
        serve_admission(&mut peer, capabilities),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    tokio::spawn(crate::play::run_session(session?, commands, outbox));
    while !link.house_panel().model.selected {
        tokio::task::yield_now().await;
    }
    link.house_world(&text(&WORLD));
    link.house_edit(1, TOWN.into());
    Ok((link, peer))
}

fn house_action(link: &crate::play::PlayLink, selection: usize) {
    #[cfg(bevy_shell)]
    {
        let panel = link.house_panel();
        assert!(link.house_submit(
            panel.activity_revision,
            &panel.model,
            &panel.fields,
            panel.fields.clone(),
            selection,
        ));
    }
    #[cfg(not(bevy_shell))]
    link.house_request(selection);
    let model = link.house_panel().model;
    assert!(
        model.pending.is_some(),
        "house action {selection}: {}",
        model.feedback
    );
}

async fn house_exchange(
    link: &crate::play::PlayLink,
    peer: &mut tokio::io::DuplexStream,
    sequence: u64,
    kind: u32,
    payload: &[u8],
) -> Result<Vec<u8>, WireError> {
    use oteryn_session::{read_frame, test_support::wire as session_wire, write_frame};
    let frame = read_frame(peer).await?;
    let command = session_wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, kind);
    write_frame(
        peer,
        &session_wire::encode_command_result(
            1,
            sequence,
            command.command_id,
            session_wire::CommandStatus::Accepted,
            payload,
        )?,
    )
    .await?;
    while link.house_panel().model.pending.is_some() {
        tokio::task::yield_now().await;
    }
    Ok(command.payload.to_vec())
}

fn house_scenario(
    future: impl std::future::Future<Output = Result<(), WireError>> + Send + 'static,
) -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(5), future).await?
                })
        })?
        .join()
        .map_err(|_| "house scenario thread failed")?
}

#[test]
fn house_gap_0515_guild_acl() -> Result<(), WireError> {
    house_scenario(async {
        let (link, mut peer) = house_session(&[49, 515]).await?;
        house_action(&link, 0);
        let page = wire::encode_house_page(&[summary(HOUSE, 7)], None, false)
            .map_err(|error| format!("{error:?}"))?;
        house_exchange(&link, &mut peer, 1, 57, &page).await?;
        link.house_edit(2, "1".into());
        link.house_edit(7, "@Silver Blades\nVice Leader@Moon Guard".into());
        link.house_edit(6, "CONFIRM".into());
        house_action(&link, 16);
        let payload = house_exchange(
            &link,
            &mut peer,
            2,
            6252,
            &wire::encode_house_result(wire::HouseDisposition::Ok, 8),
        )
        .await?;
        assert_eq!(
            wire::decode_house_guild_acl(&payload).map_err(|error| format!("{error:?}"))?,
            wire::HouseIntent {
                world: WORLD,
                house: HOUSE.into(),
                action: wire::HouseAction::GuildAcl {
                    ordered: false,
                    subowners: false,
                    revision: 7,
                    rules: vec!["@Silver Blades".into(), "Vice Leader@Moon Guard".into()]
                },
            },
        );
        assert_eq!(link.house_panel().model.page.rows[0].acl_revision, 8);
        link.house_edit(6, "CONFIRM".into());
        house_action(&link, 17);
        let payload = house_exchange(
            &link,
            &mut peer,
            3,
            6252,
            &wire::encode_house_result(wire::HouseDisposition::Conflict, 9),
        )
        .await?;
        assert!(matches!(
            wire::decode_house_guild_acl(&payload)
                .map_err(|error| format!("{error:?}"))?
                .action,
            wire::HouseAction::GuildAcl {
                ordered: false,
                subowners: true,
                revision: 8,
                ..
            }
        ));
        let panel = link.house_panel();
        assert_eq!(panel.model.page.rows[0].acl_revision, 8);
        assert!(panel.model.feedback.contains("refresh before retrying"));
        Ok(())
    })
}

fn acl_snapshot(revision: u64, guild_selectors: Option<Vec<String>>) -> Result<Vec<u8>, WireError> {
    wire::encode_house_acl_snapshot(&wire::HouseAclSnapshot {
        member_names: Vec::new(),
        revision,
        members: vec![],
        guild_selectors,
    })
    .map_err(|error| format!("{error:?}").into())
}

fn missing_guild_acl_snapshot_blocks_save(
    load: usize,
    save: usize,
    kind: u32,
) -> Result<(), WireError> {
    house_scenario(async move {
        let caps = [
            wire::CAPABILITY_HOUSE_V1,
            wire::CAPABILITY_HOUSE_GUILD_ACL_V1,
            wire::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1,
        ];
        let (link, mut peer) = house_session(&caps).await?;
        let destination_house = "oteryn:house.thais.test_row_b";
        let page = wire::encode_house_page(
            &[summary(HOUSE, 7), summary(destination_house, 8)],
            None,
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        house_action(&link, 0);
        house_exchange(&link, &mut peer, 1, 57, &page).await?;
        link.house_edit(2, "1".into());
        link.house_edit(5, "100 200 7".into());
        house_action(&link, load);
        let source = acl_snapshot(8, Some(vec!["@Old Guild".into()]))?;
        house_exchange(&link, &mut peer, 2, 57, &source).await?;
        assert_eq!(link.house_panel().fields[7], "@Old Guild");

        link.house_edit(2, "2".into());
        link.house_edit(5, "101 200 7".into());
        assert_eq!(link.house_panel().model.page.rows[1].acl_revision, 8);
        house_action(&link, load);
        house_exchange(&link, &mut peer, 3, 57, &acl_snapshot(9, None)?).await?;
        assert_house_session_ended(&link);
        link.house_edit(6, "CONFIRM".into());
        link.house_request(save);
        let panel = link.house_panel();
        assert!(
            panel.model.pending.is_none(),
            "stale guild ACL save was queued"
        );
        assert!(panel.model.page.rows.is_empty());
        assert!(panel.model.acl_snapshot.is_none());
        assert!(panel.fields[7].is_empty());

        let (link, mut peer) = house_session(&caps).await?;
        house_action(&link, 0);
        house_exchange(&link, &mut peer, 1, 57, &page).await?;
        link.house_edit(2, "2".into());
        link.house_edit(5, "101 200 7".into());
        house_action(&link, load);
        let destination = acl_snapshot(9, Some(vec![]))?;
        house_exchange(&link, &mut peer, 2, 57, &destination).await?;
        assert!(link.house_panel().fields[7].is_empty());
        assert!(link.house_panel().fields[6].is_empty());

        let other_list_save = match save {
            19 => {
                link.house_edit(5, "100 200 7".into());
                19
            }
            16 => 17,
            _ => 16,
        };
        link.house_edit(6, "CONFIRM".into());
        link.house_request(other_list_save);
        assert!(link.house_panel().model.pending.is_none());
        link.house_edit(5, "101 200 7".into());
        house_action(&link, save);
        let payload = house_exchange(
            &link,
            &mut peer,
            3,
            kind,
            &wire::encode_house_result(wire::HouseDisposition::Ok, 10),
        )
        .await?;
        let intent = if kind == 56 {
            wire::decode_house_intent_selected(&payload, true)
        } else {
            wire::decode_house_guild_acl(&payload)
        }
        .map_err(|error| format!("{error:?}"))?;
        let expected = if kind == 56 {
            wire::HouseAction::Door {
                names: Vec::new(),
                ordered: false,
                x: 101,
                y: 200,
                floor: 7,
                revision: 9,
                members: vec![],
                guild_selectors: Some(vec![]),
            }
        } else {
            wire::HouseAction::GuildAcl {
                ordered: false,
                subowners: save == 17,
                revision: 9,
                rules: vec![],
            }
        };
        assert_eq!(intent.house, destination_house);
        assert_eq!(intent.action, expected);
        Ok(())
    })
}

#[test]
fn missing_door_guild_acl_snapshot_blocks_save() -> Result<(), WireError> {
    missing_guild_acl_snapshot_blocks_save(13, 19, 56)
}

#[test]
fn missing_guest_guild_acl_snapshot_blocks_save() -> Result<(), WireError> {
    missing_guild_acl_snapshot_blocks_save(11, 16, 6252)
}

#[test]
fn missing_subowner_guild_acl_snapshot_blocks_save() -> Result<(), WireError> {
    missing_guild_acl_snapshot_blocks_save(12, 17, 6252)
}

#[test]
fn house_acl_field_two_requires_capability_752() -> Result<(), WireError> {
    house_scenario(async {
        let (link, mut peer) = house_session(&[
            wire::CAPABILITY_HOUSE_V1,
            wire::CAPABILITY_HOUSE_GUILD_ACL_V1,
        ])
        .await?;
        let page = wire::encode_house_page(&[summary(HOUSE, 7)], None, false)
            .map_err(|error| format!("{error:?}"))?;
        house_action(&link, 0);
        house_exchange(&link, &mut peer, 1, 57, &page).await?;
        link.house_edit(2, "1".into());
        house_action(&link, 11);
        house_exchange(&link, &mut peer, 2, 57, &acl_snapshot(8, None)?).await?;
        let panel = link.house_panel();
        assert_eq!(
            panel.model.acl_snapshot.and_then(|row| row.guild_selectors),
            None
        );
        assert_eq!(panel.model.page.rows[0].acl_revision, 8);

        house_action(&link, 11);
        let extended = acl_snapshot(9, Some(vec!["@Unnegotiated".into()]))?;
        house_exchange(&link, &mut peer, 3, 57, &extended).await?;
        assert_house_session_ended(&link);
        let panel = link.house_panel();
        assert!(panel.model.acl_snapshot.is_none());
        assert!(panel.fields[7].is_empty());
        Ok(())
    })
}

fn assert_house_session_ended(link: &crate::play::PlayLink) {
    use crate::play::PlayEvent;
    assert!(
        std::iter::from_fn(|| link.poll()).any(|event| matches!(
            event,
            PlayEvent::Ended(oteryn_platform_client::native_login::PublicClass::SessionUnavailable)
        )),
        "the invalid ACL reply reached the panel without ending the session"
    );
}

#[test]
fn malformed_house_acl_reply_ends_the_native_session() -> Result<(), WireError> {
    house_scenario(async {
        let (link, mut peer) = house_session(&[
            wire::CAPABILITY_HOUSE_V1,
            wire::CAPABILITY_HOUSE_GUILD_ACL_V1,
            wire::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1,
        ])
        .await?;
        let page = wire::encode_house_page(&[summary(HOUSE, 7)], None, false)
            .map_err(|error| format!("{error:?}"))?;
        house_action(&link, 0);
        house_exchange(&link, &mut peer, 1, 57, &page).await?;
        link.house_edit(2, "1".into());

        house_action(&link, 11);
        let refused = wire::encode_house_result(wire::HouseDisposition::Rejected, 0);
        house_exchange(&link, &mut peer, 2, 57, &refused).await?;
        assert!(link.house_panel().model.selected);

        house_action(&link, 11);
        let mut malformed = acl_snapshot(8, Some(vec!["@Explorers".into()]))?;
        malformed.truncate(malformed.len() - 1);
        house_exchange(&link, &mut peer, 3, 57, &malformed).await?;
        assert_house_session_ended(&link);
        Ok(())
    })
}

#[test]
fn house_gap_0614_auction_order() -> Result<(), WireError> {
    house_scenario(async {
        let (link, mut peer) = house_session(&[49, 614]).await?;
        let auction = |house: &str, ends| wire::HouseSummary {
            state: 2,
            ends_ms: Some(ends),
            ..summary(house, 7)
        };
        let cursor = "200/oteryn:house.a";
        let page = wire::encode_house_page(
            &[
                auction("oteryn:house.z", 100),
                auction("oteryn:house.a", 200),
            ],
            Some(cursor),
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        house_action(&link, 15);
        let first = house_exchange(&link, &mut peer, 1, 6390, &page).await?;
        assert_eq!(
            wire::decode_house_query(&first)
                .map_err(|error| format!("{error:?}"))?
                .cursor,
            None
        );
        let panel = link.house_panel();
        assert_eq!(panel.model.page.rows[0].house, "oteryn:house.z");
        assert_eq!(panel.model.page.cursor.as_deref(), Some(cursor));
        house_action(&link, 1);
        let page = wire::encode_house_page(&[auction(HOUSE, 300)], None, false)
            .map_err(|error| format!("{error:?}"))?;
        let next = house_exchange(&link, &mut peer, 2, 6390, &page).await?;
        assert_eq!(
            wire::decode_house_query(&next)
                .map_err(|error| format!("{error:?}"))?
                .cursor
                .as_deref(),
            Some(cursor)
        );
        let panel = link.house_panel();
        assert_eq!(panel.model.page.rows[0].house, HOUSE);
        assert!(panel.model.page.cursor.is_none());
        Ok(())
    })
}

#[test]
fn house_bid_reconnect_preserves_one_handoff_order_and_debit() -> Result<(), WireError> {
    // audit row L12-225
    house_scenario(async {
        let (link, mut peer) = house_session(&[49, 614]).await?;
        let auction = |house: &str, ends| wire::HouseSummary {
            state: 2,
            ends_ms: Some(ends),
            ..summary(house, 7)
        };
        let cursor = "200/oteryn:house.a";
        let page = wire::encode_house_page(
            &[
                auction("oteryn:house.z", 100),
                auction("oteryn:house.a", 200),
            ],
            Some(cursor),
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        house_action(&link, 15);
        let first = house_exchange(&link, &mut peer, 1, 6390, &page).await?;
        assert_eq!(
            wire::decode_house_query(&first)
                .map_err(|error| format!("{error:?}"))?
                .cursor,
            None
        );
        let panel = link.house_panel();
        assert_eq!(panel.model.page.rows[0].house, "oteryn:house.z");
        assert_eq!(panel.model.page.cursor.as_deref(), Some(cursor));
        house_action(&link, 1);
        let page = wire::encode_house_page(&[auction(HOUSE, 300)], None, false)
            .map_err(|error| format!("{error:?}"))?;
        let next = house_exchange(&link, &mut peer, 2, 6390, &page).await?;
        assert_eq!(
            wire::decode_house_query(&next)
                .map_err(|error| format!("{error:?}"))?
                .cursor
                .as_deref(),
            Some(cursor)
        );
        let panel = link.house_panel();
        assert_eq!(panel.model.page.rows[0].house, HOUSE);
        assert!(panel.model.page.cursor.is_none());
        Ok(())
    })
}

#[test]
fn house_legacy_bytes_without_0515_or_0614() -> Result<(), WireError> {
    house_scenario(async {
        let (link, mut peer) = house_session(&[49]).await?;
        let no_sort = link.house_panel();
        assert!(!no_sort.model.auction_order_selected);
        assert!(!no_sort.model.guild_acl_selected);
        link.house_request(15);
        assert!(link.house_panel().model.pending.is_none());

        house_action(&link, 0);
        let page = wire::encode_house_page(&[summary(HOUSE, 7)], Some(HOUSE), false)
            .map_err(|error| format!("{error:?}"))?;
        let query = house_exchange(&link, &mut peer, 1, 57, &page).await?;
        let legacy_query = [
            b"\x0a\x10".as_slice(),
            &WORLD,
            b"\x12\x1e",
            TOWN.as_bytes(),
            b"\x20\x01",
        ]
        .concat();
        assert_eq!(query, legacy_query);
        house_action(&link, 1);
        let page = wire::encode_house_page(&[summary("oteryn:house.thais.z", 7)], None, false)
            .map_err(|error| format!("{error:?}"))?;
        let next = house_exchange(&link, &mut peer, 2, 57, &page).await?;
        assert_eq!(
            next,
            [legacy_query.as_slice(), b"\x1a\x1b", HOUSE.as_bytes()].concat()
        );

        link.house_edit(2, "1".into());
        link.house_edit(6, "CONFIRM".into());
        link.house_request(16);
        assert!(link.house_panel().model.pending.is_none());
        let member = [3, 3, 3, 3, 3, 3, 0x70, 3, 0x80, 3, 3, 3, 3, 3, 3, 3];
        link.house_edit(4, text(&member));
        house_action(&link, 3);
        let payload = house_exchange(
            &link,
            &mut peer,
            3,
            56,
            &wire::encode_house_result(wire::HouseDisposition::Ok, 8),
        )
        .await?;
        assert_eq!(
            payload,
            [
                b"\x42\x28\x0a\x10".as_slice(),
                &WORLD,
                b"\x12\x14",
                b"oteryn:house.thais.z",
                b"\x22\x16\x08\x01\x10\x07\x1a\x10",
                &member,
            ]
            .concat()
        );
        Ok(())
    })
}
