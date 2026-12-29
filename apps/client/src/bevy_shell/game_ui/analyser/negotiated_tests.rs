use super::*;
use oteryn_session::{
    Admission, Session, analyser_catalogue as catalogue, analyser_party as hunt, read_frame,
    test_support::wire::{self, DomainSnapshot},
    write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "batch21_graph.rs"]
mod batch21_graph;
#[path = "batch23_party_split.rs"]
mod batch23_party_split;

fn link(app: &App) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

fn scenario(
    extra: &'static [u32],
    exercise: impl AsyncFnOnce(&mut App, &mut DuplexStream) -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(15), async {
                        let (mut app, outbox) = app()?;
                        let commands = app.world_mut().remove_non_send().ok_or("receiver")?;
                        let mut caps = vec![6, 10, 42];
                        caps.extend_from_slice(extra);
                        let (client, mut peer) = tokio::io::duplex(65536);
                        let (session, initial) = tokio::join!(
                            Session::admit(
                                client,
                                Admission {
                                    appearance_items: None,
                                    schema_revision: 1,
                                    character_id: wire::CharacterId::decode(&id(4))?,
                                    admission_material: b"analyser-test",
                                    client_build_id: "analyser-gap",
                                    supported_capabilities: &caps,
                                    deadline: Duration::from_secs(3),
                                }
                            ),
                            admit_peer(&mut peer, &caps),
                        );
                        initial?;
                        let task =
                            tokio::spawn(crate::play::run_session(session?, commands, outbox));
                        while !link(&app)?.party_panel().selected {
                            tokio::task::yield_now().await;
                        }
                        let result = exercise(&mut app, &mut peer).await;
                        task.abort();
                        result
                    })
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
                })
        })?
        .join()
        .map_err(|_| "analyser wire scenario failed")??;
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit_peer(peer: &mut DuplexStream, caps: &[u32]) -> TestResult {
    use wire::world_spatial_entities as world;
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial =
        world::encode_world_spatial_entities_snapshot(&world::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: id(5),
            entities: vec![world::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: world::EntityKind::Player,
                entity: world::EntityRef {
                    identity: id(5),
                    generation: 1,
                },
                position,
                detail: world::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            DomainSnapshot {
                domain_id: 15,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn command(
    peer: &mut DuplexStream,
) -> Result<(u32, u64, Vec<u8>), Box<dyn std::error::Error>> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    Ok((
        command.command_type,
        command.command_id,
        command.payload.to_vec(),
    ))
}

async fn reply(peer: &mut DuplexStream, sequence: u64, id: u64, payload: &[u8]) -> TestResult {
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, id, wire::CommandStatus::Accepted, payload)?,
    )
    .await?;
    Ok(())
}

async fn leader(app: &App, peer: &mut DuplexStream) -> TestResult {
    use wire::party;
    link(app)?.party_own_character("Leader");
    link(app)?.party_request(oteryn_client_ui::party::Intent::Refresh);
    let (kind, id, _) = command(peer).await?;
    assert_eq!(kind, party::COMMAND_TYPE_PARTY_QUERY);
    reply(
        peer,
        1,
        id,
        &party::encode_party_result(&party::PartyResult {
            disposition: party::PartyDisposition::Ok,
            shared_xp_enabled: true,
            members: vec![party::PartyEntry {
                channel: None,
                list: Vec::new(),
                handle: 7,
                name: "Leader".into(),
                leader: true,
                expires_at: 0,
                party_spell_remaining_ms: None,
            }],
            invitations: Vec::new(),
        })
        .map_err(|error| format!("{error:?}"))?,
    )
    .await?;
    while !link(app)?.party_panel().is_leader() {
        tokio::task::yield_now().await;
    }
    Ok(())
}

fn interval(
    number: u64,
    elapsed_seconds: u64,
    source: hunt::ValuationSource,
    loot_value: u64,
) -> hunt::HuntInterval {
    hunt::HuntInterval {
        number,
        elapsed_seconds,
        source,
        members: vec![hunt::Member {
            handle: 7,
            name: "Leader".into(),
            available: true,
            elapsed_seconds,
            loot_value,
            ..Default::default()
        }],
    }
}

async fn when_report(app: &mut App, expected: &str) -> TestResult {
    loop {
        app.update();
        if report(app)?.contains(expected) {
            return Ok(());
        }
        tokio::task::yield_now().await;
    }
}

#[test]
fn analyser_gap_0597_shared_party_interval() -> TestResult {
    scenario(&[597], async |app, peer| {
        leader(app, peer).await?;
        select(app, Tool::Party)?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(
            (kind, bytes.as_slice()),
            (hunt::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL, &[][..])
        );
        reply(
            peer,
            2,
            id,
            &interval(4, 61, hunt::ValuationSource::Market, 120).encode()?,
        )
        .await?;
        when_report(app, "Party interval 4 | 61 s").await?;
        click_caption(app, "Reset party interval")?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(
            (kind, bytes.as_slice()),
            (hunt::COMMAND_TYPE_ANALYSER_PARTY_RESET, &[][..])
        );
        assert!(report(app)?.contains("Party interval 4 | 61 s"));
        reply(
            peer,
            3,
            id,
            &interval(5, 0, hunt::ValuationSource::Market, 0).encode()?,
        )
        .await?;
        when_report(app, "Party interval 5 | 0 s").await?;
        assert!(report(app)?.contains("Leader | 0 | 0 | 0 | 0/0"));
        Ok(())
    })
}

#[test]
fn analyser_gap_0598_party_valuation() -> TestResult {
    scenario(&[597, 598], async |app, peer| {
        leader(app, peer).await?;
        assert!(link(app)?.analyser_item_price("202", "9"));
        select(app, Tool::Party)?;
        let (kind, id, _) = command(peer).await?;
        let initial = interval(4, 61, hunt::ValuationSource::Market, 120);
        let bytes = if kind == hunt::COMMAND_TYPE_ANALYSER_PARTY_QUERY {
            hunt::encode_reply(&initial.members)?
        } else {
            initial.encode()?
        };
        reply(peer, 2, id, &bytes).await?;
        when_report(app, "Leader | 61 | 0 | 0 | 0/120").await?;
        click_caption(app, "Use leader prices")?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(
            hunt::HuntRequest::decode(kind, &bytes)?,
            hunt::HuntRequest::Valuation(
                hunt::ValuationSource::Leader,
                vec![hunt::Price {
                    item: 202,
                    loot: Some(9),
                    supply: None
                }],
            )
        );
        reply(
            peer,
            3,
            id,
            &interval(4, 62, hunt::ValuationSource::Leader, 27).encode()?,
        )
        .await?;
        when_report(app, "Leader prices").await?;
        assert!(report(app)?.contains("Leader | 62 | 0 | 0 | 0/27"));
        click_caption(app, "Use market prices")?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(
            (kind, bytes.as_slice()),
            (hunt::COMMAND_TYPE_ANALYSER_PARTY_VALUATION, &[0][..])
        );
        reply(
            peer,
            4,
            id,
            &interval(4, 63, hunt::ValuationSource::Market, 123).encode()?,
        )
        .await?;
        when_report(app, "Leader | 63 | 0 | 0 | 0/123").await?;
        Ok(())
    })
}

#[test]
fn analyser_gap_0599_npc_mean_buy_prices() -> TestResult {
    scenario(&[599], async |app, peer| {
        use std::num::{NonZeroU16, NonZeroU32};
        use wire::analyser as facts;
        let items = [202, 203]
            .into_iter()
            .map(|id| {
                Ok(facts::AnalyserItemCount {
                    item_type: NonZeroU32::new(id).ok_or("item")?,
                    count: NonZeroU16::MIN,
                })
            })
            .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
        let payload = facts::encode_analyser_facts(&[AnalyserFact::KillLoot {
            race: None,
            corpse_items: items,
            gold: 0,
        }])
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            peer,
            &wire::encode_state_delta(1, 1, 15, 1, 2, 1, &payload)?,
        )
        .await?;
        while link(app)?.analyser_panel().loot.len() != 2 {
            tokio::task::yield_now().await;
        }
        select(app, Tool::Loot)?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(kind, catalogue::COMMAND_TYPE_ANALYSER_ITEM_QUERY);
        assert_eq!(bytes, [2, 202, 0, 0, 0, 203, 0, 0, 0]);
        reply(
            peer,
            2,
            id,
            &catalogue::encode_reply(&[
                catalogue::ItemInfo {
                    item_type: 202,
                    name: "Quoted item".into(),
                    coin_worth: 0,
                },
                catalogue::ItemInfo {
                    item_type: 203,
                    name: "Unquoted item".into(),
                    coin_worth: 0,
                },
            ])?,
        )
        .await?;
        when_report(app, "Quoted item").await?;
        click_caption(app, "NPC mean buy prices")?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(kind, catalogue::COMMAND_TYPE_ANALYSER_NPC_PRICES);
        assert_eq!(catalogue::decode_request(&bytes)?, [202, 203]);
        reply(
            peer,
            3,
            id,
            &catalogue::encode_npc_prices(&[(202, Some(17)), (203, None)])?,
        )
        .await?;
        when_report(app, "unit 17").await?;
        let text = report(app)?;
        assert!(
            text.lines()
                .any(|line| line.contains("Unquoted item") && line.contains("no NPC quote"))
        );
        assert!(text.contains("Unpriced items: 1"));
        Ok(())
    })
}

#[test]
fn analyser_legacy_party_query_bytes_without_negotiation() -> TestResult {
    scenario(&[], async |app, peer| {
        leader(app, peer).await?;
        assert!(link(app)?.analyser_item_price("202", "9"));
        select(app, Tool::Party)?;
        let (kind, id, bytes) = command(peer).await?;
        assert_eq!(kind, hunt::COMMAND_TYPE_ANALYSER_PARTY_QUERY);
        assert_eq!(bytes, [1, 0, 202, 0, 0, 0, 1, 9, 0, 0, 0, 0, 0, 0, 0]);
        reply(
            peer,
            2,
            id,
            &hunt::encode_reply(&interval(0, 61, hunt::ValuationSource::Market, 9).members)?,
        )
        .await?;
        when_report(app, "Leader | 61 | 0 | 0 | 0/9").await?;
        Ok(())
    })
}
