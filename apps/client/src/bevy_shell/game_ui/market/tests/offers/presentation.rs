use super::super::super::artwork;
use super::*;
use oteryn_session::test_support::wire as transport;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DIGEST: [u8; 32] = [7; 32];
const PRESENTATION: u32 = wire::CAPABILITY_MARKET_CATALOGUE_PRESENTATION_V1;

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admit_peer(peer: &mut DuplexStream, selected: &[u32]) -> Result<(), Error> {
    use transport::{item_view, world_map, world_spatial_entities as spatial};
    read_frame(peer).await?;
    write_frame(
        peer,
        &transport::encode_server_accepted(&transport::ServerAcceptedValue {
            game_session_id: transport::GameSessionId::decode(&id(1))?,
            world_id: transport::WorldId::decode(&id(2))?,
            channel_id: transport::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: selected,
        })?,
    )
    .await?;
    let at = transport::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let own = spatial::WorldSpatialEntity {
        entity: spatial::EntityRef {
            identity: id(4),
            generation: 1,
        },
        kind: spatial::EntityKind::Player,
        position: at,
        display_name: None,
        motion: None,
        detail: spatial::EntityDetail::Actor {
            direction: transport::world_spatial::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let entities = spatial::encode_world_spatial_entities_snapshot_with_item_handles(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: DIGEST,
            actor_position: at,
            own_identity: own.entity.identity,
            entities: vec![own],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let inventory = item_view::encode_character_inventory(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    let container = item_view::encode_open_container(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
        header: world_map::MapViewHeader {
            content_generation: DIGEST,
            bundle_digest: [8; 32],
            reset_epoch: 0,
            origin: at,
            first_visible_floor: 7,
        },
        tiles: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (1, 2, entities),
        (9, 1, inventory),
        (11, 1, container),
        (17, 1, map),
    ];
    let domains =
        domains.each_ref().map(
            |(domain_id, snapshot_type, payload)| transport::DomainSnapshot {
                domain_id: *domain_id,
                revision: 1,
                snapshot_type: *snapshot_type,
                payload,
            },
        );
    for frame in transport::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn answer_catalogue(
    peer: &mut DuplexStream,
    tier: Option<u8>,
    sequence: u64,
    reply: &wire::Reply,
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let command = transport::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, wire::COMMAND_TYPE_MARKET_DETAILS);
    assert_eq!(
        wire::decode_query(command.payload).map_err(|error| format!("{error:?}"))?,
        MarketQuery::Catalogue {
            filter: Filter {
                forge_tier: tier,
                ..default()
            },
            page: 0,
        }
    );
    if tier.is_none() {
        let legacy = br#"{"query":"Catalogue","filter":{"search":"","category":null,"vocation":null,"minimum_level":null,"maximum_level":null,"forge_class":null,"depot_only":false},"page":0}"#;
        let mut bytes = vec![8, 9, 66, (legacy.len() as u8 & 0x7f) | 0x80, 1];
        bytes.extend_from_slice(legacy);
        assert_eq!(command.payload, bytes);
    }
    let encoded = wire::encode_reply(reply).map_err(|error| format!("{error:?}"))?;
    write_frame(
        peer,
        &transport::encode_command_result(
            1,
            sequence,
            command.command_id,
            transport::CommandStatus::Accepted,
            &encoded,
        )?,
    )
    .await?;
    Ok(())
}

fn panel(app: &App) -> Result<MarketPanel, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(owner
        .play
        .as_ref()
        .ok_or("active play")?
        .link
        .market_panel())
}

async fn market_catalogue_case(negotiated: bool) -> TestResult {
    let (client, mut peer) = tokio::io::duplex(128 * 1024);
    let selected: &[u32] = if negotiated {
        &[4, 6, 18, 37, 63, PRESENTATION]
    } else {
        &[4, 6, 18, 37, 63]
    };
    let admission = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: transport::CharacterId::decode(&id(4))?,
            admission_material: b"market-presentation",
            client_build_id: "market-presentation",
            supported_capabilities: selected,
            deadline: Duration::from_secs(5),
        },
    );
    let (session, joined) = tokio::join!(admission, admit_peer(&mut peer, selected));
    joined.map_err(|error| error.to_string())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(crate::play::run_session(session?, commands, outbox));
    while !link.market_panel().selected {
        tokio::task::yield_now().await;
    }
    link.market_set_open(true);
    let mut host = HostOwner::new(None)?;
    host.phase = crate::bevy_shell::owner::Phase::Playing;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<State>()
        .add_systems(Startup, super::super::super::setup);
    install_projection(&mut app);
    artwork::install_with_root(
        &mut app,
        Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")),
    );
    app.update();
    answer_catalogue(&mut peer, None, 2, &catalogue())
        .await
        .map_err(|error| error.to_string())?;
    while panel(&app)?.details.items.is_empty() {
        tokio::task::yield_now().await;
    }
    app.update();
    assert_eq!(find(&mut app, "market.filter.tier").is_ok(), negotiated);
    if negotiated {
        edit(&mut app, "market.filter.tier", "0")?;
        click(&mut app, "market.filter.apply")?;
        assert!(
            panel(&app)?.details.pending.is_some(),
            "Apply queues the catalogue query"
        );
        let mut reply = catalogue();
        if let wire::Reply::Catalogue { items, .. } = &mut reply {
            items[0].appearance = Some(wire::Artwork {
                catalogue_digest: DIGEST,
                object_appearance_id: std::num::NonZeroU16::new(3031).ok_or("appearance")?,
            });
        }
        answer_catalogue(&mut peer, Some(0), 3, &reply)
            .await
            .map_err(|error| error.to_string())?;
        while panel(&app)?.details.pending.is_some() {
            tokio::task::yield_now().await;
        }
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0.contains("Tier 0"))
        );
        let row = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(id, action)| matches!(action.kind, Kind::Item(0)).then_some(id))
            .ok_or("projected ware row")?;
        let row = app
            .world()
            .get::<ChildOf>(row)
            .ok_or("catalogue row")?
            .parent();
        let (entity, icon) = app
            .world()
            .get::<Children>(row)
            .ok_or("ware row children")?
            .iter()
            .find_map(|child| {
                app.world()
                    .get::<artwork::Icon>(child)
                    .map(|icon| (child, icon))
            })
            .ok_or("ware artwork")?;
        assert_eq!(icon.0.object_appearance_id.get(), 3031);
        assert_eq!(icon.0.catalogue_digest, DIGEST);
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                app.update();
                let image = app
                    .world()
                    .get::<ImageNode>(entity)
                    .ok_or("ware image node")?;
                if image.color == Color::WHITE {
                    let assets = app.world().resource::<Assets<Image>>();
                    let pixels = assets
                        .get(&image.image)
                        .and_then(|asset| asset.data.as_deref())
                        .ok_or("ware artwork pixels")?;
                    assert!(
                        pixels
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|pixel| *pixel != [32, 32, 32, 255])
                    );
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "Market sprite renderer did not load the qualified artwork")??;
    }
    drop(app);
    task.await?;
    Ok(())
}

#[test]
fn gap_0588_market_catalogue_presentation() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(10), async {
                    market_catalogue_case(false).await?;
                    market_catalogue_case(true).await
                })
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
            })
        })?
        .join()
        .map_err(|_| "market presentation thread panicked")??;
    Ok(())
}
